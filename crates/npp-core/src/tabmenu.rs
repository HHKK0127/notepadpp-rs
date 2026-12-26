//! Parser for Notepad++'s optional `tabContextMenu.xml`.
//!
//! When `<config_dir>/tabContextMenu.xml` exists it replaces the default tab
//! context menu. Each `<Item>` refers to a Notepad++ menu command via
//! `MenuEntryName` / `MenuItemName` (or a numeric `id`), an optional
//! `ItemNameAs` label and an optional `FolderName` (submenu). `id="0"` is a
//! separator. The UI maps the command names to its own actions and ignores
//! unknown entries.

use std::fs;
use std::path::Path;

use quick_xml::Reader;
use quick_xml::events::Event;

/// One parsed `<Item>` entry from `tabContextMenu.xml`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TabContextMenuItem {
    pub folder: Option<String>,
    pub menu_entry: Option<String>,
    pub menu_item: Option<String>,
    pub item_name_as: Option<String>,
    pub id: Option<String>,
}

impl TabContextMenuItem {
    /// `id="0"` marks a separator.
    pub fn is_separator(&self) -> bool {
        self.id.as_deref() == Some("0")
    }
}

/// Read and parse `<dir>/tabContextMenu.xml`.
///
/// Returns `None` when the file does not exist, cannot be parsed, or contains
/// no items.
pub fn load_tab_context_menu(dir: &Path) -> Option<Vec<TabContextMenuItem>> {
    let text = fs::read_to_string(dir.join("tabContextMenu.xml")).ok()?;
    let items = parse_tab_context_menu(&text)?;
    if items.is_empty() { None } else { Some(items) }
}

/// Parse the XML text of a `tabContextMenu.xml` file.
pub fn parse_tab_context_menu(xml: &str) -> Option<Vec<TabContextMenuItem>> {
    let mut reader = Reader::from_str(xml);
    let mut items = Vec::new();
    loop {
        match reader.read_event() {
            Ok(Event::Empty(e)) | Ok(Event::Start(e)) if e.local_name().as_ref() == b"Item" => {
                let mut item = TabContextMenuItem::default();
                for attr in e.attributes().flatten() {
                    let raw = String::from_utf8_lossy(&attr.value);
                    let value = quick_xml::escape::unescape(&raw)
                        .map(|v| v.into_owned())
                        .unwrap_or_else(|_| raw.into_owned());
                    match attr.key.as_ref() {
                        b"FolderName" => item.folder = Some(value),
                        b"MenuEntryName" => item.menu_entry = Some(value),
                        b"MenuItemName" => item.menu_item = Some(value),
                        b"ItemNameAs" => item.item_name_as = Some(value),
                        b"id" => item.id = Some(value),
                        _ => {}
                    }
                }
                items.push(item);
            }
            Ok(Event::Eof) => break,
            Err(_) => return None,
            _ => {}
        }
    }
    Some(items)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_folders_labels_and_separators() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8" ?>
<NotepadPlus>
  <TabContextMenu>
    <Item MenuEntryName="File" MenuItemName="Close"/>
    <Item FolderName="Close Multiple Tabs" MenuEntryName="File" MenuItemName="Close All to the Left"/>
    <Item FolderName="Close Multiple Tabs" MenuEntryName="File" MenuItemName="Close All to the Right" ItemNameAs="Right only"/>
    <Item id="0"/>
    <Item id="44048"/>
  </TabContextMenu>
</NotepadPlus>"#;
        let items = parse_tab_context_menu(xml).unwrap();
        assert_eq!(items.len(), 5);
        assert_eq!(items[0].menu_item.as_deref(), Some("Close"));
        assert_eq!(items[1].folder.as_deref(), Some("Close Multiple Tabs"));
        assert_eq!(items[2].item_name_as.as_deref(), Some("Right only"));
        assert!(items[3].is_separator());
        assert_eq!(items[4].id.as_deref(), Some("44048"));
    }

    #[test]
    fn decodes_xml_entities_in_attributes() {
        let xml = r#"<TabContextMenu><Item MenuItemName="Close" ItemNameAs="Close &amp; All" /></TabContextMenu>"#;
        let items = parse_tab_context_menu(xml).unwrap();
        assert_eq!(items[0].item_name_as.as_deref(), Some("Close & All"));
    }

    #[test]
    fn missing_file_returns_none() {
        let dir = std::env::temp_dir().join(format!("npp-tabmenu-{}", std::process::id()));
        assert!(load_tab_context_menu(&dir).is_none());
    }
}
