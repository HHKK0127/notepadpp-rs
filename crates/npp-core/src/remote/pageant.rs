//! Windows PuTTY Pageant integration for SFTP agent authentication.
//!
//! PuTTY's Pageant speaks the SSH agent protocol (the same message framing and
//! message types as OpenSSH's `ssh-agent`) over Windows IPC:
//!
//! - PuTTY 0.75 and later listen on a per-user named pipe named
//!   `\\.\pipe\pageant.<username>.<obfuscated-suffix>`. The suffix is derived
//!   from the current user name and DPAPI-protected memory, so it is not a
//!   fixed public pipe name.
//! - Older Pageant versions use `WM_COPYDATA` sent to the `Pageant` window with
//!   a `PageantRequest<cookie>` shared-memory mapping.
//!
//! `russh` 0.67.1 already ships a Windows-only `pageant` transport crate and
//! `AgentClient::connect_pageant()`, which tries the named pipe first and
//! falls back to the `WM_COPYDATA` transport. We reuse that transport and
//! `AgentClient`'s protocol codec instead of duplicating either one:
//!
//! - Each frame is `u32` big-endian length (excluding the length field),
//!   followed by a one-byte message type and the payload.
//! - `SSH_AGENTC_REQUEST_IDENTITIES` (11) receives
//!   `SSH_AGENT_IDENTITIES_ANSWER` (12): a `u32` count followed by
//!   `(string public_key_blob, string comment)` entries. OpenSSH user
//!   certificates are returned as `*-cert-v01@openssh.com` blobs and are
//!   parsed as certificate identities.
//! - `SSH_AGENTC_SIGN_REQUEST` (13) carries `(string key_blob, string data,
//!   u32 flags)` and receives either `SSH_AGENT_SIGN_RESPONSE` (14) with a
//!   `string signature_blob` or `SSH_AGENT_FAILURE` (5).
//! - RSA SHA-2 is selected with flags `SSH_AGENT_RSA_SHA2_256` (2) or
//!   `SSH_AGENT_RSA_SHA2_512` (4). Flags 0 means legacy `ssh-rsa` (SHA-1),
//!   which this client never requests; if the server only offers legacy
//!   `ssh-rsa`, RSA identities are skipped.
//!
//! Pageant itself supports RSA, DSA, ECDSA, Ed25519 and Ed448 keys (including
//! certificate variants). This client's `ssh-key`/`russh` feature set supports
//! Ed25519, RSA and ECDSA (P-256/P-384/P-521) plain and certificate
//! identities; unsupported identity blobs (for example DSA or Ed448) fail
//! identity parsing with a key error rather than being silently misused.
//!
//! Integration with SFTP keeps the existing priority
//! `key file > ssh-agent > password`: `RemoteConnection::use_ssh_agent` with an
//! empty `key_path` selects agent authentication. On Windows the OpenSSH agent
//! named pipe (`\\.\pipe\openssh-ssh-agent`) is tried first for backward
//! compatibility; if it cannot be opened, exceeds the per-step timeout (for
//! example while `russh` retries a busy named pipe), or has no usable
//! identities, Pageant is tried as a fallback. Both use the same
//! `AgentClient` identity handling and RSA SHA-2 policy.
//!
//! The transport is Windows-only and has not been verified against a live
//! Pageant instance in this environment; the mock-agent protocol tests below
//! exercise the shared `AgentClient` wire codec on every platform, and the
//! bounded-step/fallback helpers in `sftp` are unit tested on every platform.

#[cfg(windows)]
use russh::keys::agent::client::{AgentClient, AgentStream};

/// Boxed agent client used on Windows so the OpenSSH agent pipe and Pageant
/// transport can share one type in `sftp`.
#[cfg(windows)]
pub(super) type PageantAgentClient = AgentClient<Box<dyn AgentStream + Send + Unpin>>;

/// Connect to a running PuTTY Pageant instance.
///
/// The returned error contains only transport details (never credentials or
/// key material). `russh`'s Pageant transport tries the per-user named pipe
/// first and the legacy `WM_COPYDATA` transport second.
#[cfg(windows)]
pub(super) async fn connect_pageant_agent() -> Result<PageantAgentClient, String> {
    let client = AgentClient::connect_pageant()
        .await
        .map_err(|error| match &error {
            russh::keys::Error::Pageant(pageant_error) => {
                format!("Pageant transport error: {pageant_error:?}")
            }
            other => other.to_string(),
        })?;
    Ok(client.dynamic())
}

#[cfg(test)]
mod tests {
    use std::future::Future;

    use russh::keys::agent::client::AgentClient;
    use russh::keys::{HashAlg, PublicKey};
    use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

    const ED25519_PUBLIC_KEY: &str =
        "AAAAC3NzaC1lZDI1NTE5AAAAIMubjuRD+jZiv0YsIHDHcvZdAjLuLu9NE0XBdVKiOkQr";
    const ECDSA_PUBLIC_KEY: &str = "AAAAE2VjZHNhLXNoYTItbmlzdHAyNTYAAAAIbmlzdHAyNTYAAABBBO9gqSiRfA1aw+jlls9EeOQ7ctdj+QqWGcMaLW3REBlNWFqmWQZ8AC8bl+mNL1s/bX0Ne2nw7B480Q2Ccv7EIjM=";
    const RSA_PUBLIC_KEY: &str = "AAAAB3NzaC1yc2EAAAADAQABAAABAQCH5JwzmixWI6u8zY1tlBw55YOayvHInNMQUJity3S0EFgMbYPImhVm745CSOMYr+EIhTYsJVm/myMyMbYMnSPmGA9wM1PY+H4o5qkU/gXERtAy4etBukzHSPVMXR+isbc3lrkhsQC5JyJg8VkywUEsshJgXwfsZqwoaLwI9YFyl3Yt7jDBg9Kf3PP6D+l4Yj8SDS65o8ulEv/QGzu947jkAeFdH94h0F3Om4sFC78f0JF0LvXmv9tjSrGT4LjfbsSXUSFHmTFv0988af1M0b8x6b6KfMM69TP8a4ucFpYPKgT1VHhx3HPmkzRu/yMI8HQOFojJ4qmqiqO5TgNydsph";

    const AGENT_FAILURE: u8 = 5;
    const AGENTC_REQUEST_IDENTITIES: u8 = 11;
    const AGENT_IDENTITIES_ANSWER: u8 = 12;
    const AGENTC_SIGN_REQUEST: u8 = 13;
    const AGENT_SIGN_RESPONSE: u8 = 14;
    const SSH_AGENT_RSA_SHA2_256: u32 = 2;
    const SSH_AGENT_RSA_SHA2_512: u32 = 4;

    fn parse_public_key(encoded: &str) -> PublicKey {
        russh::keys::parse_public_key_base64(encoded).unwrap()
    }

    fn write_ssh_string(buffer: &mut Vec<u8>, bytes: &[u8]) {
        buffer.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
        buffer.extend_from_slice(bytes);
    }

    fn read_ssh_string<'a>(buffer: &mut &'a [u8]) -> &'a [u8] {
        let len = u32::from_be_bytes(buffer[..4].try_into().unwrap()) as usize;
        *buffer = &buffer[4..];
        let (value, rest) = buffer.split_at(len);
        *buffer = rest;
        value
    }

    fn signature_blob(algorithm: &str, signature: &[u8]) -> Vec<u8> {
        let mut blob = Vec::new();
        write_ssh_string(&mut blob, algorithm.as_bytes());
        write_ssh_string(&mut blob, signature);
        blob
    }

    async fn write_agent_frame(stream: &mut DuplexStream, body: &[u8]) {
        stream
            .write_all(&(body.len() as u32).to_be_bytes())
            .await
            .unwrap();
        stream.write_all(body).await.unwrap();
        stream.flush().await.unwrap();
    }

    async fn read_agent_frame(stream: &mut DuplexStream) -> Vec<u8> {
        let mut len = [0u8; 4];
        stream.read_exact(&mut len).await.unwrap();
        let len = u32::from_be_bytes(len) as usize;
        let mut body = vec![0u8; len];
        stream.read_exact(&mut body).await.unwrap();
        body
    }

    fn block_on<F: Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(future)
    }

    /// The Pageant transport is a byte stream carrying standard SSH agent
    /// frames. Exercise the exact request/response bytes through the same
    /// `AgentClient` used for Pageant on Windows: identities answer parsing
    /// and RSA SHA-2 sign flags (2 = SHA-256, 4 = SHA-512), plus failure.
    #[test]
    fn mock_pageant_agent_identities_and_rsa_sign_flags() {
        let ed25519 = parse_public_key(ED25519_PUBLIC_KEY);
        let ecdsa = parse_public_key(ECDSA_PUBLIC_KEY);
        let rsa = parse_public_key(RSA_PUBLIC_KEY);

        block_on(async move {
            let (client, server_stream) = tokio::io::duplex(64 * 1024);
            let server_task = tokio::spawn(async move {
                let mut stream = server_stream;
                let frame = read_agent_frame(&mut stream).await;
                assert_eq!(frame, vec![AGENTC_REQUEST_IDENTITIES]);

                let mut answer = vec![AGENT_IDENTITIES_ANSWER];
                answer.extend_from_slice(&3u32.to_be_bytes());
                for (key, comment) in [
                    (&ed25519, "ed25519-key"),
                    (&rsa, "rsa-key"),
                    (&ecdsa, "ecdsa-key"),
                ] {
                    let blob = key.to_bytes().unwrap();
                    write_ssh_string(&mut answer, &blob);
                    write_ssh_string(&mut answer, comment.as_bytes());
                }
                write_agent_frame(&mut stream, &answer).await;

                let rsa_blob = rsa.to_bytes().unwrap();
                for (flags, expected_algorithm, data) in [
                    (
                        SSH_AGENT_RSA_SHA2_256,
                        "rsa-sha2-256",
                        &b"payload-sha256"[..],
                    ),
                    (
                        SSH_AGENT_RSA_SHA2_512,
                        "rsa-sha2-512",
                        &b"payload-sha512"[..],
                    ),
                ] {
                    let frame = read_agent_frame(&mut stream).await;
                    assert_eq!(frame[0], AGENTC_SIGN_REQUEST);
                    let mut rest = &frame[1..];
                    assert_eq!(read_ssh_string(&mut rest), rsa_blob);
                    assert_eq!(read_ssh_string(&mut rest), data);
                    assert_eq!(rest, flags.to_be_bytes());

                    let signature = signature_blob(expected_algorithm, &[0x5a; 64]);
                    let mut response = vec![AGENT_SIGN_RESPONSE];
                    write_ssh_string(&mut response, &signature);
                    write_agent_frame(&mut stream, &response).await;
                }

                let frame = read_agent_frame(&mut stream).await;
                assert_eq!(frame[0], AGENTC_SIGN_REQUEST);
                let mut rest = &frame[1..];
                assert_eq!(read_ssh_string(&mut rest), ed25519.to_bytes().unwrap());
                assert_eq!(read_ssh_string(&mut rest), b"fail");
                assert_eq!(rest, 0u32.to_be_bytes());
                write_agent_frame(&mut stream, &[AGENT_FAILURE]).await;
            });

            let mut agent = AgentClient::connect(client);
            let identities = agent.request_identities().await.unwrap();
            assert_eq!(identities.len(), 3);
            assert_eq!(identities[0].comment(), "ed25519-key");
            assert_eq!(identities[1].comment(), "rsa-key");
            assert_eq!(identities[2].comment(), "ecdsa-key");
            assert!(identities[0].public_key().algorithm().is_ed25519());
            assert!(identities[1].public_key().algorithm().is_rsa());
            assert_eq!(
                identities[2].public_key().algorithm().as_str(),
                "ecdsa-sha2-nistp256"
            );

            for (hash_alg, data) in [
                (HashAlg::Sha256, &b"payload-sha256"[..]),
                (HashAlg::Sha512, &b"payload-sha512"[..]),
            ] {
                let signed = agent
                    .sign_request(&identities[1], Some(hash_alg), data.to_vec())
                    .await
                    .unwrap();
                assert!(signed.starts_with(data));
                let mut trailing = &signed[data.len()..];
                let signature_bytes = read_ssh_string(&mut trailing);
                assert!(trailing.is_empty());
                let mut signature = signature_bytes;
                let algorithm = std::str::from_utf8(read_ssh_string(&mut signature)).unwrap();
                assert_eq!(
                    algorithm,
                    match hash_alg {
                        HashAlg::Sha256 => "rsa-sha2-256",
                        HashAlg::Sha512 => "rsa-sha2-512",
                        _ => unreachable!(),
                    }
                );
                assert_eq!(read_ssh_string(&mut signature), &[0x5a; 64]);
                assert!(signature.is_empty());
            }

            let failure = agent
                .sign_request(&identities[0], None, b"fail".to_vec())
                .await;
            assert!(failure.is_err());
            server_task.await.unwrap();
        });
    }
}
