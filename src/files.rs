use crate::library::Page;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Read, Write},
    path::Path,
};
use tempfile::NamedTempFile;

#[derive(Clone, Serialize, Deserialize)]
pub struct FileLink {
    digest: String,
    encoding: Encoding,
    crlf: bool,
    pub pending: bool,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
enum Encoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
}

fn invalid(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

fn decode(bytes: &[u8]) -> io::Result<(Encoding, String)> {
    let (encoding, text) = if bytes.starts_with(b"\xff\xfe") || bytes.starts_with(b"\xfe\xff") {
        let le = bytes[0] == 0xff;
        if !bytes.len().is_multiple_of(2) {
            return Err(invalid("Incomplete UTF-16 file"));
        }
        let units: Vec<_> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| {
                if le {
                    u16::from_le_bytes(*p)
                } else {
                    u16::from_be_bytes(*p)
                }
            })
            .collect();
        (
            if le {
                Encoding::Utf16Le
            } else {
                Encoding::Utf16Be
            },
            String::from_utf16(&units).map_err(|_| invalid("Invalid UTF-16 text"))?,
        )
    } else {
        let bom = bytes.strip_prefix(b"\xef\xbb\xbf");
        (
            if bom.is_some() {
                Encoding::Utf8Bom
            } else {
                Encoding::Utf8
            },
            std::str::from_utf8(bom.unwrap_or(bytes))
                .map_err(|_| invalid("Open UTF-8 or BOM-marked UTF-16 text files."))?
                .to_owned(),
        )
    };
    if text.contains('\0') {
        return Err(invalid("Binary files cannot be edited as text."));
    }
    Ok((encoding, text))
}

fn uses_crlf(body: &str) -> bool {
    body.contains("\r\n")
        && body
            .match_indices('\n')
            .all(|(i, _)| i > 0 && body.as_bytes()[i - 1] == b'\r')
}

pub fn open(path: &Path) -> io::Result<Page> {
    let bytes = fs::read(path)?;
    let (encoding, mut body) = decode(&bytes)?;
    let crlf = uses_crlf(&body);
    if crlf {
        body = body.replace("\r\n", "\n");
    }
    Ok(Page {
        title: path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        body,
        source_path: Some(path.to_owned()),
        link: Some(FileLink {
            digest: blake3::hash(&bytes).to_hex().to_string(),
            encoding,
            crlf,
            pending: false,
        }),
        ..Page::default()
    })
}

fn encode(body: &str, link: &FileLink) -> Vec<u8> {
    let body = if link.crlf {
        body.replace("\r\n", "\n").replace('\n', "\r\n")
    } else {
        body.to_owned()
    };
    match link.encoding {
        Encoding::Utf8 => body.into_bytes(),
        Encoding::Utf8Bom => [&b"\xef\xbb\xbf"[..], body.as_bytes()].concat(),
        Encoding::Utf16Le | Encoding::Utf16Be => {
            let mut data = Vec::new();
            for u in std::iter::once(0xfeff).chain(body.encode_utf16()) {
                let pair = if matches!(link.encoding, Encoding::Utf16Le) {
                    u.to_le_bytes()
                } else {
                    u.to_be_bytes()
                };
                data.extend(pair);
            }
            data
        }
    }
}

pub fn same_path(left: &Path, right: &Path) -> bool {
    left == right || same_file::is_same_file(left, right).unwrap_or(false)
}

pub fn save_as(page: &mut Page, path: &Path) -> io::Result<()> {
    if page.body.contains('\0') {
        return Err(invalid(
            "The page contains a NUL character and cannot be reopened as text.",
        ));
    }
    let existing_link = if page
        .source_path
        .as_deref()
        .is_some_and(|old| same_path(old, path))
    {
        page.link.clone()
    } else {
        None
    };
    let link = if path.try_exists()? {
        let baseline = match existing_link {
            Some(link) => link,
            None => open(path)?.link.expect("opened file has a link"),
        };
        let mut draft = Page {
            body: page.body.clone(),
            source_path: Some(path.to_owned()),
            link: Some(FileLink {
                pending: true,
                ..baseline
            }),
            ..Default::default()
        };
        flush(&mut draft)?;
        draft.link
    } else {
        let mut link = page.link.clone().unwrap_or(FileLink {
            digest: String::new(),
            encoding: Encoding::Utf8,
            crlf: uses_crlf(&page.body),
            pending: false,
        });
        let bytes = encode(&page.body, &link);
        let mut tmp = NamedTempFile::new_in(
            path.parent()
                .ok_or_else(|| invalid("Missing destination directory"))?,
        )?;
        tmp.write_all(&bytes)?;
        tmp.as_file().sync_all()?;
        tmp.persist_noclobber(path)?;
        link.digest = blake3::hash(&bytes).to_hex().to_string();
        link.pending = false;
        Some(link)
    };
    page.source_path = Some(path.to_owned());
    page.link = link;
    Ok(())
}

pub fn flush(page: &mut Page) -> io::Result<()> {
    let Some(link) = page.link.as_mut().filter(|link| link.pending) else {
        return Ok(());
    };
    let path = page
        .source_path
        .as_ref()
        .ok_or_else(|| invalid("Missing linked path"))?
        .canonicalize()?;
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1 | 4);
    }
    let mut current = options.open(&path)?;
    let mut old = Vec::new();
    current.read_to_end(&mut old)?;
    let bytes = encode(&page.body, link);
    if old != bytes {
        if current.metadata()?.permissions().readonly() {
            return Err(io::Error::other("File is read-only."));
        }
        if blake3::hash(&old).to_hex().as_str() != link.digest {
            return Err(io::Error::other(
                "File changed outside XA Notes. Use File → Keep as notebook copy, then reopen the disk version.",
            ));
        }
        let mut tmp = NamedTempFile::new_in(path.parent().unwrap())?;
        tmp.write_all(&bytes)?;
        tmp.as_file().sync_all()?;
        #[cfg(windows)]
        replace_windows(&path, tmp)?;
        #[cfg(not(windows))]
        tmp.persist(path)?;
    }
    link.digest = blake3::hash(&bytes).to_hex().to_string();
    link.pending = false;
    Ok(())
}

/// Attach the disk baseline without replacing the notebook draft.
pub fn link_draft(page: &mut Page, disk: Page) {
    let matches = page.body.replace("\r\n", "\n") == disk.body.replace("\r\n", "\n");
    page.link = disk.link.map(|mut link| {
        link.pending = !matches;
        link
    });
}

#[cfg(windows)]
fn replace_windows(target: &Path, temp: NamedTempFile) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn ReplaceFileW(
            target: *const u16,
            replacement: *const u16,
            backup: *const u16,
            flags: u32,
            exclude: *mut std::ffi::c_void,
            reserved: *mut std::ffi::c_void,
        ) -> i32;
    }
    let tmp = temp.into_temp_path();
    let wide = |p: &Path| {
        p.as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<_>>()
    };
    let to = wide(target);
    let from = wide(&tmp);
    // Both strings remain live and NUL-terminated throughout this synchronous call.
    let ok = unsafe {
        ReplaceFileW(
            to.as_ptr(),
            from.as_ptr(),
            std::ptr::null(),
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn linked_file_saves_preserve_encoding_and_refuse_stale_or_missing_targets() {
        for (initial, expected) in [
            (b"a\r\nb".as_slice(), b"a\r\nb\r\nc".as_slice()),
            (b"\xef\xbb\xbfa\nb", b"\xef\xbb\xbfa\nb\nc"),
            (b"\xff\xfea\0", b"\xff\xfea\0\n\0c\0"),
            (b"\xfe\xff\0a", b"\xfe\xff\0a\0\n\0c"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("file.md");
            fs::write(&path, initial).unwrap();
            let mut p = open(&path).unwrap();
            p.body.push_str("\nc");
            p.link.as_mut().unwrap().pending = true;
            flush(&mut p).unwrap();
            assert_eq!(fs::read(&path).unwrap(), expected);
            p.body.push('!');
            p.link.as_mut().unwrap().pending = true;
            fs::write(&path, "external edit").unwrap();
            assert!(flush(&mut p).is_err());
            assert_eq!(fs::read(&path).unwrap(), b"external edit");
            assert!(p.link.as_ref().unwrap().pending);
            fs::remove_file(&path).unwrap();
            assert!(flush(&mut p).is_err());
            assert!(!path.exists());
        }
    }
}
