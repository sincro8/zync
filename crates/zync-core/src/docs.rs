//! Google Docs, Sheets, Slides…: `.gdoc` shortcut files and export formats
//! (`docs/07-drive-api.md`, "Google Docs: tipos e export"; ADR 0005).

use crate::Email;
use crate::config::DocsMode;
use crate::drive::mime;
use crate::store::{Node, NodeKind};

/// `(resource type, URL path)` used by the official client in `.gdoc` files.
fn kind_of(mime_type: &str) -> (&'static str, &'static str) {
    match mime_type {
        mime::DOCUMENT => ("document", "document"),
        mime::SPREADSHEET => ("spreadsheet", "spreadsheets"),
        mime::PRESENTATION => ("presentation", "presentation"),
        mime::DRAWING => ("drawing", "drawings"),
        mime::FORM => ("form", "forms"),
        _ => ("file", ""),
    }
}

/// Where the document opens in the browser.
pub fn doc_url(mime_type: &str, id: &str) -> String {
    match kind_of(mime_type) {
        (_, "") => format!("https://drive.google.com/open?id={id}"),
        (_, path) => format!("https://docs.google.com/{path}/d/{id}/edit"),
    }
}

/// The node's own webViewLink, except for shortcuts (theirs points at the shortcut).
fn own_link(node: &Node) -> Option<&str> {
    node.link.as_deref().filter(|_| node.target_id.is_none())
}

/// The item's page on Drive (`OpenInBrowser`); `None` before it reaches Drive.
pub fn web_url(node: &Node) -> Option<String> {
    let id = node.remote_id();
    Some(match node.kind {
        NodeKind::Root | NodeKind::MyDrive => "https://drive.google.com/drive/my-drive".into(),
        NodeKind::SharedWithMe => "https://drive.google.com/drive/shared-with-me".into(),
        NodeKind::SharedDrives => "https://drive.google.com/drive/shared-drives".into(),
        NodeKind::Folder | NodeKind::SharedDrive => {
            format!("https://drive.google.com/drive/folders/{}", id?)
        }
        NodeKind::GDoc => match own_link(node) {
            Some(link) => link.to_owned(),
            None => doc_url(node.mime.as_deref().unwrap_or_default(), id?),
        },
        NodeKind::File | NodeKind::Shortcut => match own_link(node) {
            Some(link) => link.to_owned(),
            None => format!("https://drive.google.com/file/d/{}/view", id?),
        },
    })
}

/// MIME type the document is exported to; forms have no export.
pub fn export_mime(mime_type: &str) -> Option<&'static str> {
    Some(match mime_type {
        mime::DOCUMENT => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        mime::SPREADSHEET => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        mime::PRESENTATION => {
            "application/vnd.openxmlformats-officedocument.presentationml.presentation"
        }
        mime::DRAWING => "image/png",
        _ => return None,
    })
}

/// Whether the node shows the exported file instead of a `.gdoc` shortcut.
pub fn is_exported(node: &Node, docs_mode: DocsMode) -> bool {
    node.kind == NodeKind::GDoc
        && docs_mode == DocsMode::Export
        && node.mime.as_deref().and_then(export_mime).is_some()
}

/// Content of the `.gdoc`/`.gsheet`/… file, as the official client writes it:
/// `{"url": …, "doc_id": …, "email": …, "resource_id": "document:<id>"}`.
pub fn shortcut_json(node: &Node, email: &Email) -> Option<String> {
    let id = node.remote_id()?;
    let mime_type = node.mime.as_deref().unwrap_or_default();
    let url = own_link(node).map_or_else(|| doc_url(mime_type, id), str::to_owned);
    let quote = |value: &str| serde_json::Value::from(value).to_string();
    let resource = format!("{}:{id}", kind_of(mime_type).0);
    Some(format!(
        "{{\"url\": {}, \"doc_id\": {}, \"email\": {}, \"resource_id\": {}}}",
        quote(&url),
        quote(id),
        quote(email.as_str()),
        quote(&resource)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(link: Option<&str>, target: Option<&str>) -> Node {
        Node {
            inode: 9,
            drive_id: Some("doc1".into()),
            parent: Some(2),
            name: "Plano.gdoc".into(),
            remote_name: Some("Plano".into()),
            kind: NodeKind::GDoc,
            mime: Some(mime::DOCUMENT.into()),
            size: 0,
            mtime_ms: 0,
            ctime_ms: 0,
            md5: None,
            version: Some(3),
            listed_at: None,
            target_id: target.map(Into::into),
            shared_drive: None,
            link: link.map(Into::into),
            state: crate::store::LocalState::Clean,
            writable: true,
        }
    }

    #[test]
    fn shortcut_json_is_valid_and_complete() {
        let email = Email::parse("t@example.com").unwrap();
        let node = doc(
            Some("https://docs.google.com/document/d/doc1/edit?usp=drivesdk"),
            None,
        );
        let json = shortcut_json(&node, &email).unwrap();
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(
            value["url"],
            "https://docs.google.com/document/d/doc1/edit?usp=drivesdk"
        );
        assert_eq!(value["doc_id"], "doc1");
        assert_eq!(value["email"], "t@example.com");
        assert_eq!(value["resource_id"], "document:doc1");
    }

    #[test]
    fn a_shortcut_to_a_doc_points_at_the_target() {
        let email = Email::parse("t@example.com").unwrap();
        let node = doc(
            Some("https://drive.google.com/file/d/shortcut"),
            Some("target9"),
        );
        let value: serde_json::Value =
            serde_json::from_str(&shortcut_json(&node, &email).unwrap()).unwrap();
        assert_eq!(
            value["url"],
            "https://docs.google.com/document/d/target9/edit"
        );
        assert_eq!(value["doc_id"], "target9");
    }

    #[test]
    fn urls_and_exports() {
        assert_eq!(
            doc_url(mime::SPREADSHEET, "x"),
            "https://docs.google.com/spreadsheets/d/x/edit"
        );
        assert_eq!(
            doc_url(mime::FORM, "x"),
            "https://docs.google.com/forms/d/x/edit"
        );
        assert_eq!(
            doc_url("application/vnd.google-apps.jam", "x"),
            "https://drive.google.com/open?id=x"
        );
        assert_eq!(export_mime(mime::DRAWING), Some("image/png"));
        assert_eq!(export_mime(mime::FORM), None);
        let node = doc(None, None);
        assert!(is_exported(&node, DocsMode::Export));
        assert!(!is_exported(&node, DocsMode::Shortcut));
        let form = Node {
            mime: Some(mime::FORM.into()),
            ..doc(None, None)
        };
        assert!(!is_exported(&form, DocsMode::Export));
    }

    #[test]
    fn web_pages_of_items() {
        let node = doc(None, None);
        assert_eq!(
            web_url(&node).as_deref(),
            Some("https://docs.google.com/document/d/doc1/edit")
        );
        let file = Node {
            kind: NodeKind::File,
            mime: Some("application/pdf".into()),
            ..doc(None, None)
        };
        assert_eq!(
            web_url(&file).as_deref(),
            Some("https://drive.google.com/file/d/doc1/view")
        );
        let pending = Node {
            drive_id: None,
            ..file
        };
        assert_eq!(web_url(&pending), None);
    }
}
