//! Native folder picker for Linux: XDG Desktop Portal first (works inside Flatpak too),
//! falling back to `zenity` or `kdialog` when the portal isn't available.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

/// Opens a native directory picker. Returns `None` if cancelled or no dialog backend works.
pub fn pick_folder(title: &str, initial: Option<&Path>) -> Option<PathBuf> {
    if let Ok(picked) = pick_via_portal(title, initial) {
        return picked;
    }
    if let Some(picked) = pick_via_zenity(title, initial) {
        return picked;
    }
    pick_via_kdialog(title, initial).flatten()
}

fn portal_sender_segment(unique_name: &str) -> String {
    unique_name.trim_start_matches(':').replace('.', "_")
}

fn pick_via_portal(title: &str, initial: Option<&Path>) -> anyhow::Result<Option<PathBuf>> {
    let conn = Connection::session()?;
    let unique = conn.unique_name().map(|n| n.as_str()).unwrap_or("");
    anyhow::ensure!(!unique.is_empty(), "D-Bus session has no unique name");

    let token = format!("hearthlink_{}_{:x}", std::process::id(), rand::random::<u32>());
    let sender = portal_sender_segment(unique);
    let req_path = format!("/org/freedesktop/portal/desktop/request/{sender}/{token}");

    let req_proxy = Proxy::new(&conn, "org.freedesktop.portal.Desktop", req_path.as_str(), "org.freedesktop.portal.Request")?;
    // Subscribe before calling OpenFile so a fast response cannot be missed.
    let signals = req_proxy.receive_signal("Response")?;

    let mut options: HashMap<&str, Value<'_>> = HashMap::new();
    options.insert("handle_token", Value::from(token));
    options.insert("directory", Value::from(true));
    options.insert("modal", Value::from(true));
    let folder_bytes: Vec<u8>;
    if let Some(dir) = initial.filter(|p| p.is_dir()) {
        use std::os::unix::ffi::OsStrExt;
        let mut b = dir.as_os_str().as_bytes().to_vec();
        b.push(0);
        folder_bytes = b;
        options.insert("current_folder", Value::from(folder_bytes.as_slice()));
    }

    let chooser = Proxy::new(
        &conn,
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.FileChooser",
    )?;
    let _handle: OwnedObjectPath = chooser.call("OpenFile", &("", title, options))?;

    let Some(msg) = signals.into_iter().next() else {
        return Ok(None);
    };
    let (code, results): (u32, HashMap<String, OwnedValue>) = msg.body().deserialize()?;
    if code != 0 {
        return Ok(None);
    }
    let Some(uris_val) = results.get("uris") else {
        return Ok(None);
    };
    let uris: Vec<String> = uris_val.clone().try_into()?;
    Ok(uris.first().and_then(|u| file_uri_to_path(u)))
}

fn pick_via_zenity(title: &str, initial: Option<&Path>) -> Option<Option<PathBuf>> {
    let mut cmd = crate::core::host_command(Path::new("zenity"), None);
    cmd.args(["--file-selection", "--directory"]).arg(format!("--title={title}"));
    if let Some(dir) = initial.filter(|p| p.is_dir()) {
        let s = dir.display().to_string();
        let with_slash = if s.ends_with('/') { s } else { format!("{s}/") };
        cmd.arg(format!("--filename={with_slash}"));
    }
    let out = cmd.stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    if !out.status.success() {
        return Some(None);
    }
    let p = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Some((!p.is_empty()).then(|| PathBuf::from(p)))
}

fn pick_via_kdialog(title: &str, initial: Option<&Path>) -> Option<Option<PathBuf>> {
    let mut cmd = crate::core::host_command(Path::new("kdialog"), None);
    cmd.arg("--getexistingdirectory");
    if let Some(dir) = initial.filter(|p| p.is_dir()) {
        cmd.arg(dir);
    } else {
        cmd.arg(".");
    }
    cmd.args(["--title", title]);
    let out = cmd.stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    if !out.status.success() {
        return Some(None);
    }
    let p = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Some((!p.is_empty()).then(|| PathBuf::from(p)))
}

/// Converts a `file://` URI (or plain absolute path) to a `PathBuf`, percent-decoding UTF-8 bytes.
pub(crate) fn file_uri_to_path(uri: &str) -> Option<PathBuf> {
    let raw = if let Some(rest) = uri.strip_prefix("file://localhost") {
        rest
    } else if let Some(rest) = uri.strip_prefix("file://") {
        rest
    } else if uri.starts_with('/') {
        uri
    } else {
        return None;
    };
    let bytes = percent_decode(raw.as_bytes())?;
    use std::os::unix::ffi::OsStringExt;
    Some(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
}

fn percent_decode(input: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        if input[i] == b'%' {
            let hi = hex_digit(*input.get(i + 1)?)?;
            let lo = hex_digit(*input.get(i + 2)?)?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(input[i]);
            i += 1;
        }
    }
    Some(out)
}

fn hex_digit(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_file_uris() {
        assert_eq!(
            file_uri_to_path("file:///home/user/Games/World%20of%20Warcraft"),
            Some(PathBuf::from("/home/user/Games/World of Warcraft"))
        );
        assert_eq!(
            file_uri_to_path("file:///home/user/Spiele%20%C3%BCber/WoW"),
            Some(PathBuf::from("/home/user/Spiele über/WoW"))
        );
        assert_eq!(file_uri_to_path("file://localhost/tmp/wow"), Some(PathBuf::from("/tmp/wow")));
        assert_eq!(file_uri_to_path("/home/user/wow"), Some(PathBuf::from("/home/user/wow")));
        assert_eq!(file_uri_to_path("https://example.com/wow"), None);
    }

    #[test]
    fn cleans_portal_sender() {
        assert_eq!(portal_sender_segment(":1.42"), "1_42");
        assert_eq!(portal_sender_segment(":1.105.3"), "1_105_3");
    }
}
