//! `zync ls <email> [path]`: lists a My Drive folder straight from the API (debugging).

use chrono::Local;
use zync_core::drive::{File, MY_DRIVE_ROOT};
use zync_core::fmt;
use zync_core::i18n::Lang;

use crate::Context;
use crate::failure::Failure;
use crate::messages::fill;

pub async fn run(ctx: &Context, email: &str, path: Option<&str>) -> Result<(), Failure> {
    let msg = ctx.msg;
    let email = crate::session::parse_email(ctx, email)?;
    let drive = crate::session::drive_for(ctx, &email).await?;
    let drive_err = |err| Failure::drive(ctx, err, Some(&email));

    let segments: Vec<&str> = path
        .unwrap_or_default()
        .split('/')
        .filter(|segment| !segment.is_empty() && *segment != ".")
        .collect();
    let mut folder_id = MY_DRIVE_ROOT.to_owned();
    for (index, segment) in segments.iter().enumerate() {
        let walked = segments[..=index].join("/");
        let matches = drive
            .find_children_named(&folder_id, segment)
            .await
            .map_err(drive_err)?;
        // Drive allows duplicate names; a folder wins, then the oldest item.
        let chosen = matches
            .iter()
            .find(|file| file.is_folder())
            .or(matches.first());
        match chosen {
            None => return Err(Failure::User(fill(msg.err_not_found, &[("path", &walked)]))),
            Some(file) if file.is_folder() => folder_id.clone_from(&file.id),
            Some(file) if index + 1 == segments.len() => {
                print_entries(std::slice::from_ref(file), ctx.lang);
                return Ok(());
            }
            Some(_) => {
                return Err(Failure::User(fill(
                    msg.err_not_folder,
                    &[("path", &walked)],
                )));
            }
        }
    }

    let mut files = drive
        .list_all_children(&folder_id)
        .await
        .map_err(drive_err)?;
    files.sort_by_cached_key(|file| (!file.is_folder(), file.name.to_lowercase()));
    if files.is_empty() {
        println!("{}", msg.empty_folder);
    } else {
        print_entries(&files, ctx.lang);
    }
    Ok(())
}

/// One line per item, like `ls -l`: kind, size, local modification time, name.
/// Kind: `d` folder, `g` Google Docs/Sheets/…, `l` Drive shortcut, `-` file.
fn print_entries(files: &[File], lang: Lang) {
    for file in files {
        let kind = if file.is_folder() {
            'd'
        } else if file.is_google_doc() {
            'g'
        } else if file.is_shortcut() {
            'l'
        } else {
            '-'
        };
        let size = file
            .size
            .map_or_else(|| "-".to_owned(), |size| fmt::bytes(size, lang));
        let modified = file
            .modified_time
            .map(|time| {
                time.with_timezone(&Local)
                    .format("%Y-%m-%d %H:%M")
                    .to_string()
            })
            .unwrap_or_default();
        let suffix = if file.is_folder() { "/" } else { "" };
        println!("{kind}  {size:>9}  {modified:<16}  {}{suffix}", file.name);
    }
}
