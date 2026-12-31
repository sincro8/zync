//! Mount table lookups (Linux `/proc/self/mountinfo`).

use std::fs;
use std::io;
use std::path::Path;

/// Whether `path` is a mount point, per `/proc/self/mountinfo`.
pub fn is_mount_point(path: &Path) -> io::Result<bool> {
    let Ok(path) = path.canonicalize() else {
        return Ok(false);
    };
    let mountinfo = fs::read_to_string("/proc/self/mountinfo")?;
    Ok(mountinfo
        .lines()
        .filter_map(|line| line.split(' ').nth(4))
        .any(|mount| Path::new(&unescape(mount)) == path))
}

/// Undoes the octal escapes of mountinfo (`\040` is a space).
fn unescape(field: &str) -> String {
    let bytes = field.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let octal = bytes
            .get(i + 1..i + 4)
            .filter(|d| bytes[i] == b'\\' && d.iter().all(|b| (b'0'..=b'7').contains(b)));
        match octal {
            Some(digits) => {
                out.push(
                    digits
                        .iter()
                        .fold(0_u8, |acc, d| acc.wrapping_mul(8).wrapping_add(d - b'0')),
                );
                i += 4;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unescapes_mountinfo_paths() {
        assert_eq!(
            unescape("/home/t/Google\\040Drive/a@b.io"),
            "/home/t/Google Drive/a@b.io"
        );
        assert_eq!(unescape("/plain"), "/plain");
        assert_eq!(unescape("/tab\\011x"), "/tab\tx");
        assert_eq!(unescape("/back\\\\slash"), "/back\\\\slash");
    }

    #[test]
    fn root_is_a_mount_point_and_a_missing_path_is_not() {
        assert!(is_mount_point(Path::new("/")).unwrap());
        assert!(!is_mount_point(Path::new("/definitely/not/here")).unwrap());
    }
}
