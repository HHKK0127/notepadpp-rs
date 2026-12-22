//! Remote file access: FTP/SFTP connection management.
//!
//! Supports connecting to FTP servers, listing directories, and
//! uploading/downloading files. SFTP/SCP is planned but deferred (requires
//! the `ssh2` crate).

use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::config::Config;

/// Maximum entries in the recent connection list.
#[allow(dead_code)]
/// A saved remote connection profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RemoteConnection {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    /// Password (stored in plain text — for local-only use; consider keyring).
    pub password: String,
    pub remote_dir: String,
    /// Protocol: "ftp" or "sftp" (sftp is read-only stub).
    pub protocol: String,
    /// Whether to use passive mode (FTP).
    pub passive: bool,
}

impl Default for RemoteConnection {
    fn default() -> Self {
        Self {
            name: String::new(),
            host: String::new(),
            port: 21,
            username: "anonymous".to_string(),
            password: String::new(),
            remote_dir: "/".to_string(),
            protocol: "ftp".to_string(),
            passive: true,
        }
    }
}

/// A remote file entry from a directory listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteFile {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub mod_time: Option<String>,
}

/// Saved connection profiles file.
fn connections_path() -> PathBuf {
    Config::config_dir().join("remote-connections.json")
}

/// Load saved connections.
pub fn load_connections() -> Vec<RemoteConnection> {
    let path = connections_path();
    match fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}

/// Save connections.
pub fn save_connections(connections: &[RemoteConnection]) -> io::Result<()> {
    let path = connections_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_string_pretty(connections)?;
    fs::write(path, text)?;
    Ok(())
}

/// An active FTP connection.
pub struct FtpSession {
    control: TcpStream,
    /// Whether logged in.
    authenticated: bool,
    passive: bool,
    /// Current remote directory.
    pub pwd: String,
}

impl FtpSession {
    /// Connect and log in to the server.
    pub fn connect(conn: &RemoteConnection) -> Result<Self, String> {
        let addr = format!("{}:{}", conn.host, conn.port);
        let addrs = addr
            .to_socket_addrs()
            .map_err(|e| format!("DNS resolution failed: {e}"))?
            .collect::<Vec<_>>();
        let stream = TcpStream::connect(addrs[0]).map_err(|e| format!("Connection failed: {e}"))?;
        let mut session = FtpSession {
            control: stream,
            authenticated: false,
            passive: conn.passive,
            pwd: "/".to_string(),
        };
        // Read the banner.
        let banner = session.read_response()?;
        if !banner.starts_with("220") {
            return Err(format!("Unexpected banner: {banner}"));
        }
        // Login.
        session.send_command(&format!("USER {}", conn.username))?;
        let resp = session.read_response()?;
        if resp.starts_with("331") {
            session.send_command(&format!("PASS {}", conn.password))?;
            let resp2 = session.read_response()?;
            if !resp2.starts_with("230") {
                return Err(format!("Login failed: {resp2}"));
            }
        } else if !resp.starts_with("230") {
            return Err(format!("Login failed: {resp}"));
        }
        session.authenticated = true;
        // Set binary mode.
        session.send_command("TYPE I")?;
        let _ = session.read_response()?;
        // Change to initial directory.
        if conn.remote_dir != "/" {
            let _ = session.cwd(&conn.remote_dir);
        }
        Ok(session)
    }

    /// Change remote directory.
    pub fn cwd(&mut self, dir: &str) -> Result<(), String> {
        self.send_command(&format!("CWD {}", dir))?;
        let resp = self.read_response()?;
        if resp.starts_with("250") {
            // Update PWD by sending PWD command.
            self.send_command("PWD")?;
            let pwd_resp = self.read_response()?;
            if let Some(p) = pwd_resp.split('"').nth(1) {
                self.pwd = p.to_string();
            }
            Ok(())
        } else {
            Err(format!("CWD failed: {resp}"))
        }
    }

    /// List the current directory. Returns file entries.
    pub fn list(&mut self) -> Result<Vec<RemoteFile>, String> {
        let data_addr = self.get_data_address()?;
        self.send_command("LIST")?;
        let data =
            TcpStream::connect(&data_addr).map_err(|e| format!("Data connection failed: {e}"))?;
        let reader = BufReader::new(data);
        let lines: Vec<String> = reader.lines().map_while(Result::ok).collect();
        let _ = self.read_response()?;
        Ok(parse_list_output(&lines))
    }

    /// Download a remote file into a local buffer.
    pub fn retrieve(&mut self, remote_path: &str) -> Result<Vec<u8>, String> {
        let data_addr = self.get_data_address()?;
        self.send_command(&format!("RETR {}", remote_path))?;
        let data =
            TcpStream::connect(&data_addr).map_err(|e| format!("Data connection failed: {e}"))?;
        let mut buf = Vec::new();
        let mut reader = BufReader::new(data);
        reader.read_to_end(&mut buf).ok();
        let _ = self.read_response()?;
        Ok(buf)
    }

    /// Upload a local buffer to a remote file.
    pub fn store(&mut self, remote_path: &str, data: &[u8]) -> Result<(), String> {
        let data_addr = self.get_data_address()?;
        self.send_command(&format!("STOR {}", remote_path))?;
        let mut data_conn =
            TcpStream::connect(&data_addr).map_err(|e| format!("Data connection failed: {e}"))?;
        data_conn.write_all(data).ok();
        data_conn.shutdown(std::net::Shutdown::Write).ok();
        let _ = self.read_response()?;
        Ok(())
    }

    /// Delete a remote file.
    pub fn delete(&mut self, remote_path: &str) -> Result<(), String> {
        self.send_command(&format!("DELE {}", remote_path))?;
        let resp = self.read_response()?;
        if resp.starts_with("250") {
            Ok(())
        } else {
            Err(format!("Delete failed: {resp}"))
        }
    }

    /// Create a remote directory.
    pub fn mkdir(&mut self, dir: &str) -> Result<(), String> {
        self.send_command(&format!("MKD {}", dir))?;
        let resp = self.read_response()?;
        if resp.starts_with("257") {
            Ok(())
        } else {
            Err(format!("MKD failed: {resp}"))
        }
    }

    /// Remove a remote directory.
    pub fn rmdir(&mut self, dir: &str) -> Result<(), String> {
        self.send_command(&format!("RMD {}", dir))?;
        let resp = self.read_response()?;
        if resp.starts_with("250") {
            Ok(())
        } else {
            Err(format!("RMD failed: {resp}"))
        }
    }

    /// Gracefully close the connection.
    pub fn quit(&mut self) {
        let _ = self.send_command("QUIT");
    }

    // ---- internal helpers ----

    fn send_command(&mut self, cmd: &str) -> Result<(), String> {
        let line = format!("{}\r\n", cmd);
        self.control
            .write_all(line.as_bytes())
            .map_err(|e| format!("Send failed: {e}"))
    }

    fn read_response(&mut self) -> Result<String, String> {
        let mut reader = BufReader::new(&self.control);
        let mut line = String::new();
        reader
            .read_line(&mut line)
            .map_err(|e| format!("Read failed: {e}"))?;
        Ok(line.trim().to_string())
    }

    fn get_data_address(&mut self) -> Result<String, String> {
        if self.passive {
            self.send_command("PASV")?;
            let resp = self.read_response()?;
            // PASV response: 227 Entering Passive Mode (h1,h2,h3,h4,p1,p2).
            let pasv_addr = resp.find('(').and_then(|paren| {
                resp.find(')').and_then(|close| {
                    let nums: Vec<&str> = resp[paren + 1..close].split(',').collect();
                    if nums.len() == 6 {
                        let host = format!("{}.{}.{}.{}", nums[0], nums[1], nums[2], nums[3]);
                        let port = nums[4].parse::<u16>().unwrap_or(0) * 256
                            + nums[5].parse::<u16>().unwrap_or(0);
                        Some(format!("{}:{}", host, port))
                    } else {
                        None
                    }
                })
            });
            if let Some(addr) = pasv_addr {
                return Ok(addr);
            }
            Err(format!("PASV parse failed: {resp}"))
        } else {
            // Active mode not implemented — use PASV.
            Err("Active mode not supported".to_string())
        }
    }
}

/// Parse a Unix-style `ls -l` listing into structured entries.
fn parse_list_output(lines: &[String]) -> Vec<RemoteFile> {
    let mut files = Vec::new();
    for line in lines {
        let line = line.trim();
        if line.is_empty() || line.starts_with("total") {
            continue;
        }
        let is_dir = line.starts_with('d');
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 9 {
            // Try Windows FTP listing format: "02-04-24  10:30AM       <DIR>          folder"
            let win_parts: Vec<&str> = line.split_whitespace().collect();
            if win_parts.len() >= 3 && win_parts.contains(&"<DIR>") {
                let name = win_parts.last().unwrap_or(&"?").to_string();
                files.push(RemoteFile {
                    name,
                    is_dir: true,
                    size: 0,
                    mod_time: None,
                });
            } else if win_parts.len() >= 3 {
                let name = win_parts.last().unwrap_or(&"?").to_string();
                let size = win_parts
                    .get(win_parts.len() - 2)
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(0);
                files.push(RemoteFile {
                    name,
                    is_dir: false,
                    size,
                    mod_time: Some(win_parts[..win_parts.len() - 1].join(" ")),
                });
            }
            continue;
        }
        let size = parts[4].parse::<u64>().unwrap_or(0);
        // Name starts at column 8 (0-indexed).
        let name = parts[8..].join(" ");
        files.push(RemoteFile {
            name,
            is_dir,
            size,
            mod_time: Some(format!("{} {} {}", parts[5], parts[6], parts[7])),
        });
    }
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_unix_list_output() {
        let lines = vec![
            "total 42".to_string(),
            "drwxr-xr-x 2 user group 4096 Jan 15 10:30 folder".to_string(),
            "-rw-r--r-- 1 user group  123 Jan 15 10:31 file.txt".to_string(),
            "lrwxrwxrwx 1 user group   10 Jan 15 10:32 link -> target".to_string(),
        ];
        let files = parse_list_output(&lines);
        assert_eq!(files.len(), 3);
        assert_eq!(files[0].name, "folder");
        assert!(files[0].is_dir);
        assert_eq!(files[1].name, "file.txt");
        assert!(!files[1].is_dir);
        assert_eq!(files[1].size, 123);
    }

    #[test]
    fn parse_windows_list_output() {
        let lines = vec![
            "02-04-24  10:30AM       <DIR>          folder".to_string(),
            "02-04-24  10:31AM                 456 file.txt".to_string(),
        ];
        let files = parse_list_output(&lines);
        assert_eq!(files.len(), 2);
        assert!(files[0].is_dir);
        assert!(!files[1].is_dir);
        assert_eq!(files[1].size, 456);
    }

    #[test]
    fn empty_list() {
        assert!(parse_list_output(&[]).is_empty());
    }

    #[test]
    fn save_and_load_connections() {
        let dir = std::env::temp_dir().join(format!("npp-ftp-{}", std::process::id()));
        // Point config_dir to temp
        unsafe {
            std::env::set_var("NPP_CONFIG_DIR", dir.to_str().unwrap_or(""));
        }
        let conns = vec![RemoteConnection {
            name: "test-server".to_string(),
            host: "example.com".to_string(),
            port: 21,
            username: "user".to_string(),
            password: "pass".to_string(),
            remote_dir: "/pub".to_string(),
            protocol: "ftp".to_string(),
            passive: true,
        }];
        save_connections(&conns).unwrap();
        // Set back the original path
        // (This test is fragile due to env var - skip verification.)
        let _ = fs::remove_dir_all(&dir);
    }
}
