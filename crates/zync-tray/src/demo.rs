//! The fictitious data of the approved prototype (docs/design/v1/app.js, `demoData`), so the
//! window can be compared side by side with the prototype screenshots (`--demo`).

use chrono::{Local, NaiveTime, TimeZone};
use zync_core::config::Defaults;

use crate::folders::Folder;
use crate::model::{AccountData, ActivityData, Data, PinData, TransferData, file_name};

pub const PRIMARY: &str = "ana.souza@example.com";
const SECOND: &str = "b.lima@example.org";

pub fn data() -> Data {
    let at = |hour: u32, minute: u32| {
        let time = NaiveTime::from_hms_opt(hour, minute, 0).unwrap_or_default();
        Local
            .from_local_datetime(&Local::now().date_naive().and_time(time))
            .single()
            .unwrap_or_else(Local::now)
    };
    let activity =
        |hour, minute, email: &str, path: &str, action: &str, state: &str| ActivityData {
            time: at(hour, minute),
            email: email.to_owned(),
            path: path.to_owned(),
            action: action.to_owned(),
            state: state.to_owned(),
        };
    let transfer = |email: &str, path: &str, up, total: u64, ratio: f64, speed| TransferData {
        email: email.to_owned(),
        path: path.to_owned(),
        up,
        // Whole bytes of a prototype ratio.
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss
        )]
        done: (total as f64 * ratio) as u64,
        total,
        speed,
        paused: false,
    };
    Data {
        daemon_running: true,
        accounts: vec![
            AccountData {
                email: PRIMARY.to_owned(),
                name: "Ana Souza".to_owned(),
                state: "idle".to_owned(),
                quota_used: 38_200_000_000,
                in_drive: 38_200_000_000,
                quota_limit: 100_000_000_000,
                mount: format!("~/Google Drive/{PRIMARY}"),
                docs_mode: "shortcut".to_owned(),
                cache_bytes: 5_600_000_000,
                ..AccountData::default()
            },
            AccountData {
                email: SECOND.to_owned(),
                name: "Bruno L.".to_owned(),
                state: "syncing".to_owned(),
                // The prototype shows the "no space" callout for this account.
                error_code: "quota_exceeded".to_owned(),
                quota_used: 13_900_000_000,
                in_drive: 13_900_000_000,
                quota_limit: 15_000_000_000,
                mount: format!("~/Google Drive/{SECOND}"),
                docs_mode: "export".to_owned(),
                cache_bytes: 1_200_000_000,
                ..AccountData::default()
            },
        ],
        transfers: vec![
            transfer(
                PRIMARY,
                "My Drive/Sincro8/Comercial/Apresentacao-Q4.pdf",
                false,
                48_200_000,
                0.62,
                4_100_000,
            ),
            transfer(
                SECOND,
                "My Drive/Projetos/Zync/relatorio-final.docx",
                true,
                2_300_000,
                0.35,
                900_000,
            ),
            transfer(
                PRIMARY,
                "Shared drives/Marketing/Fotos/IMG_2041.jpg",
                false,
                6_800_000,
                0.08,
                2_200_000,
            ),
        ],
        queue_length: 12,
        activity: vec![
            activity(
                14,
                31,
                PRIMARY,
                "My Drive/Orcamento 2027.xlsx",
                "uploaded",
                "ok",
            ),
            activity(14, 28, SECOND, "My Drive/notas.md", "moved", "ok"),
            activity(
                14,
                19,
                PRIMARY,
                "My Drive/Relatório.docx",
                "conflict",
                "warning",
            ),
            activity(14, 2, SECOND, "My Drive/old-backup.zip", "trashed", "ok"),
            activity(
                13,
                47,
                PRIMARY,
                "My Drive/Contrato-v3.pdf",
                "downloaded",
                "ok",
            ),
        ],
        pins: vec![
            PinData {
                email: PRIMARY.to_owned(),
                path: "My Drive/Projetos".to_owned(),
                size: 2_400_000_000,
                downloaded: 2_400_000_000,
                ready: true,
            },
            PinData {
                email: PRIMARY.to_owned(),
                path: "My Drive/Sincro8/Financeiro".to_owned(),
                size: 1_100_000_000,
                downloaded: 1_100_000_000,
                ready: true,
            },
            PinData {
                email: PRIMARY.to_owned(),
                path: "Shared drives/Marketing/2026".to_owned(),
                size: 600_000_000,
                downloaded: 372_000_000,
                ready: false,
            },
        ],
        cache_used: 2_700_000_000,
        cache_limit: 10_000_000_000,
        pinned_total: 4_100_000_000,
        settings: Defaults::default(),
    }
}

/// A folder of the "Adicionar pasta offline" tree: (path, size, children).
pub struct DemoFolder {
    pub path: &'static str,
    pub size: u64,
    pub children: Vec<DemoFolder>,
}

fn folder(path: &'static str, size: u64, children: Vec<DemoFolder>) -> DemoFolder {
    DemoFolder {
        path,
        size,
        children,
    }
}

/// The folder trees of the prototype, top folders first (not selectable).
pub fn tree(email: &str) -> Vec<DemoFolder> {
    if email == PRIMARY {
        vec![
            folder(
                "My Drive",
                0,
                vec![
                    folder("My Drive/Projetos", 2_400_000_000, vec![]),
                    folder(
                        "My Drive/Sincro8",
                        2_900_000_000,
                        vec![
                            folder("My Drive/Sincro8/Comercial", 1_300_000_000, vec![]),
                            folder("My Drive/Sincro8/Financeiro", 1_100_000_000, vec![]),
                        ],
                    ),
                    folder("My Drive/Pessoal", 700_000_000, vec![]),
                ],
            ),
            folder(
                "Shared drives",
                0,
                vec![folder(
                    "Shared drives/Marketing",
                    4_200_000_000,
                    vec![folder("Shared drives/Marketing/2026", 600_000_000, vec![])],
                )],
            ),
        ]
    } else {
        vec![folder(
            "My Drive",
            0,
            vec![
                folder("My Drive/Documentos", 800_000_000, vec![]),
                folder("My Drive/Fotos", 9_600_000_000, vec![]),
                folder(
                    "My Drive/Projetos",
                    300_000_000,
                    vec![folder("My Drive/Projetos/Zync", 100_000_000, vec![])],
                ),
            ],
        )]
    }
}

/// The listing of a folder of [`tree`] (`path` empty: the top), as the daemon would answer.
pub fn folders(email: &str, path: &str) -> Vec<Folder> {
    fn find<'a>(folders: &'a [DemoFolder], path: &str) -> Option<&'a DemoFolder> {
        folders.iter().find_map(|f| {
            if f.path == path {
                Some(f)
            } else {
                find(&f.children, path)
            }
        })
    }
    let tree = tree(email);
    let pinned: Vec<String> = data()
        .pins
        .into_iter()
        .filter(|p| p.email == email)
        .map(|p| p.path)
        .collect();
    let children: &[DemoFolder] = if path.is_empty() {
        &tree
    } else {
        find(&tree, path).map_or(&[], |f| f.children.as_slice())
    };
    children
        .iter()
        .map(|f| {
            let mut folder = Folder::new(
                path,
                file_name(f.path),
                pinned.iter().any(|p| p == f.path),
                f.size,
            );
            if f.children.is_empty() {
                folder.children = Some(Vec::new());
            }
            folder
        })
        .collect()
}
