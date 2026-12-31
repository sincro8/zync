//! The folder tree of "Adicionar pasta offline": folders are listed when expanded; the top
//! folders of an account (My Drive, Shared drives, Shared with me) only group.

use zync_core::fmt;
use zync_core::i18n::Lang;

use crate::ui::FolderItem;

#[derive(Debug, Clone, PartialEq)]
pub struct Folder {
    pub path: String,
    pub name: String,
    pub size: u64,
    pub pinned: bool,
    pub checked: bool,
    pub expanded: bool,
    /// `None` until listed.
    pub children: Option<Vec<Folder>>,
}

impl Folder {
    pub fn new(parent: &str, name: &str, pinned: bool, size: u64) -> Self {
        let path = if parent.is_empty() {
            name.to_owned()
        } else {
            format!("{parent}/{name}")
        };
        Self {
            path,
            name: name.to_owned(),
            size,
            pinned,
            checked: false,
            expanded: false,
            children: None,
        }
    }
}

/// The tree of one account.
#[derive(Debug, Default)]
pub struct Tree {
    pub email: String,
    pub roots: Vec<Folder>,
    /// Paths being listed.
    pending: Vec<String>,
}

/// What a click on a row asks for.
#[derive(Debug, PartialEq, Eq)]
pub enum Toggle {
    /// Expanded or collapsed with what is known.
    Done,
    /// Expanded; the children of this path must be listed.
    List(String),
}

impl Tree {
    pub fn new(email: &str) -> Self {
        Self {
            email: email.to_owned(),
            ..Self::default()
        }
    }

    fn find_mut<'a>(folders: &'a mut [Folder], path: &str) -> Option<&'a mut Folder> {
        for folder in folders {
            if folder.path == path {
                return Some(folder);
            }
            if path.starts_with(&format!("{}/", folder.path))
                && let Some(children) = folder.children.as_mut()
            {
                return Self::find_mut(children, path);
            }
        }
        None
    }

    /// Children of `parent` (empty: the top) arrived.
    pub fn listed(&mut self, parent: &str, children: Vec<Folder>) {
        self.pending.retain(|path| path != parent);
        if parent.is_empty() {
            self.roots = children;
            return;
        }
        if let Some(folder) = Self::find_mut(&mut self.roots, parent) {
            folder.children = Some(children);
        }
    }

    /// The row at `index` of [`Tree::rows`] was expanded or collapsed.
    pub fn toggle(&mut self, index: usize) -> Toggle {
        let Some(path) = self
            .visible()
            .get(index)
            .map(|(_, folder)| folder.path.clone())
        else {
            return Toggle::Done;
        };
        let Some(folder) = Self::find_mut(&mut self.roots, &path) else {
            return Toggle::Done;
        };
        folder.expanded = !folder.expanded;
        if folder.expanded && folder.children.is_none() && !self.pending.contains(&path) {
            self.pending.push(path.clone());
            return Toggle::List(path);
        }
        Toggle::Done
    }

    /// Expands `path` (when opening the dialog on My Drive).
    pub fn expand(&mut self, path: &str) -> Toggle {
        let Some(folder) = Self::find_mut(&mut self.roots, path) else {
            return Toggle::Done;
        };
        folder.expanded = true;
        if folder.children.is_none() && !self.pending.iter().any(|p| p == path) {
            self.pending.push(path.to_owned());
            return Toggle::List(path.to_owned());
        }
        Toggle::Done
    }

    pub fn check(&mut self, index: usize, checked: bool) {
        let Some(path) = self
            .visible()
            .get(index)
            .map(|(_, folder)| folder.path.clone())
        else {
            return;
        };
        if let Some(folder) = Self::find_mut(&mut self.roots, &path)
            && !folder.pinned
        {
            folder.checked = checked;
        }
    }

    fn visible(&self) -> Vec<(usize, &Folder)> {
        fn walk<'a>(folders: &'a [Folder], depth: usize, out: &mut Vec<(usize, &'a Folder)>) {
            for folder in folders {
                out.push((depth, folder));
                if folder.expanded
                    && let Some(children) = &folder.children
                {
                    walk(children, depth + 1, out);
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.roots, 0, &mut out);
        out
    }

    /// The checked folders that are not offline yet, outermost only (a checked folder
    /// already brings what is inside).
    pub fn selected(&self) -> Vec<(String, u64)> {
        fn walk(folders: &[Folder], out: &mut Vec<(String, u64)>) {
            for folder in folders {
                if folder.checked && !folder.pinned {
                    out.push((folder.path.clone(), folder.size));
                } else if let Some(children) = &folder.children {
                    walk(children, out);
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.roots, &mut out);
        out
    }

    pub fn rows(&self, lang: Lang) -> Vec<FolderItem> {
        self.visible()
            .into_iter()
            .map(|(depth, folder)| FolderItem {
                path: folder.path.as_str().into(),
                name: folder.name.as_str().into(),
                depth: i32::try_from(depth).unwrap_or(0),
                top: depth == 0,
                expanded: folder.expanded,
                leaf: folder.children.as_ref().is_some_and(Vec::is_empty),
                loading: folder.expanded && self.pending.contains(&folder.path),
                checked: folder.checked || folder.pinned,
                pinned: folder.pinned,
                size: fmt::bytes(folder.size, lang).into(),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> Tree {
        let mut tree = Tree::new("a@b.c");
        tree.listed(
            "",
            vec![
                Folder::new("", "My Drive", false, 0),
                Folder::new("", "Shared drives", false, 0),
            ],
        );
        tree
    }

    #[test]
    fn expanding_lists_once_and_shows_children() {
        let mut tree = tree();
        assert_eq!(tree.expand("My Drive"), Toggle::List("My Drive".into()));
        assert_eq!(tree.expand("My Drive"), Toggle::Done);
        assert!(tree.rows(Lang::En)[0].loading);
        tree.listed(
            "My Drive",
            vec![
                Folder::new("My Drive", "Projetos", true, 2_000),
                Folder::new("My Drive", "Fotos", false, 9_000),
            ],
        );
        let rows = tree.rows(Lang::En);
        let names: Vec<&str> = rows.iter().map(|row| row.name.as_str()).collect();
        assert_eq!(names, ["My Drive", "Projetos", "Fotos", "Shared drives"]);
        assert!(rows[0].top && !rows[1].top);
        assert!(rows[1].checked, "offline folders show checked");
        assert_eq!(rows[2].path.as_str(), "My Drive/Fotos");
        // Collapsing hides the children; expanding again does not list again.
        assert_eq!(tree.toggle(0), Toggle::Done);
        assert_eq!(tree.rows(Lang::En).len(), 2);
        assert_eq!(tree.toggle(0), Toggle::Done);
        assert_eq!(tree.rows(Lang::En).len(), 4);
    }

    #[test]
    fn selection_skips_offline_and_nested() {
        let mut tree = tree();
        tree.expand("My Drive");
        let mut fotos = Folder::new("My Drive", "Fotos", false, 9_000);
        fotos.children = Some(vec![Folder::new("My Drive/Fotos", "2026", false, 1_000)]);
        fotos.expanded = true;
        tree.listed(
            "My Drive",
            vec![Folder::new("My Drive", "Projetos", true, 2_000), fotos],
        );
        tree.check(1, true); // offline already: stays as is
        tree.check(3, true); // My Drive/Fotos/2026
        assert_eq!(tree.selected(), [("My Drive/Fotos/2026".to_owned(), 1_000)]);
        tree.check(2, true); // My Drive/Fotos brings 2026 with it
        assert_eq!(tree.selected(), [("My Drive/Fotos".to_owned(), 9_000)]);
    }
}
