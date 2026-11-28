//! EXIF metadata: read it for the properties, change a few fields, remove the
//! location or everything.
//!
//! Pictures come from anywhere, so their metadata is untrusted input. All parsing
//! and writing runs in a short-lived helper process (`aco-images --exif …`, the
//! same binary): a malformed file can at worst end the helper, never the viewer.
//! Files are changed through a `.part` copy next to them and then renamed, so a
//! failed write leaves the original untouched; permissions are kept.

use std::collections::BTreeMap;
use std::io::{BufRead, Cursor, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use little_exif::exif_tag::ExifTag;
use little_exif::ifd::ExifTagGroup;
use little_exif::filetype::FileExtension;
use little_exif::metadata::Metadata;
use little_exif::rational::uR64;

/// Fields the properties can change (key, EXIF tag).
pub const EDITABLE: [&str; 4] = ["description", "artist", "copyright", "taken"];

/// Raw values from the helper: make, model, lens, software, description, artist,
/// copyright, taken ("YYYY:MM:DD HH:MM:SS"), exposure (seconds), fnumber, iso,
/// focal (mm), focal35, flash (0/1), lat, lon, alt (decimal), writable (0/1).
pub type Info = BTreeMap<String, String>;

// ---- parent side ------------------------------------------------------------------------

fn helper(args: &[&str], path: &Path, input: Option<&str>) -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut child = Command::new(exe)
        .arg("--exif")
        .args(args)
        .arg(path)
        .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
        let _ = stdin.write_all(text.as_bytes());
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let message = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        Err(if message.is_empty() { "unreadable metadata".to_owned() } else { message })
    }
}

/// The metadata of `path` (blocking: call it off the UI thread).
pub fn read(path: &Path) -> Result<Info, String> {
    let text = helper(&["read"], path, None)?;
    Ok(text
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect())
}

/// Set (or with an empty value remove) the editable fields in `changes`.
pub fn write(path: &Path, changes: &[(&str, String)]) -> Result<(), String> {
    let input: String = changes
        .iter()
        .map(|(key, value)| format!("{key}\t{}\n", clean(value)))
        .collect();
    helper(&["write"], path, Some(&input)).map(drop)
}

/// Remove the GPS position (and everything else of the GPS block).
pub fn remove_location(path: &Path) -> Result<(), String> {
    helper(&["strip-location"], path, None).map(drop)
}

/// Remove all metadata; only the orientation stays so the picture stays upright.
pub fn remove_all(path: &Path) -> Result<(), String> {
    helper(&["strip-all"], path, None).map(drop)
}

/// Carry the metadata of `source` over to `target` (a freshly saved, upright
/// copy): orientation 1, without the old thumbnail and pixel sizes.
pub fn copy(source: &Path, target: &Path) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let out = Command::new(exe)
        .args(["--exif", "copy"])
        .arg(source)
        .arg(target)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
    }
}

/// "2024:06:01 14:30:00" <-> "2024-06-01 14:30" for editing; None if invalid.
pub fn date_from_input(text: &str) -> Option<String> {
    let text = text.trim();
    let (date, time) = text.split_once([' ', 'T']).unwrap_or((text, "00:00"));
    let d: Vec<u32> = date.split(['-', ':', '.', '/']).map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let mut t: Vec<u32> = time.split(':').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    t.resize(3, 0);
    let ok = d.len() == 3
        && (1800..=9999).contains(&d[0])
        && (1..=12).contains(&d[1])
        && (1..=31).contains(&d[2])
        && t[0] < 24
        && t[1] < 60
        && t[2] < 60;
    ok.then(|| format!("{:04}:{:02}:{:02} {:02}:{:02}:{:02}", d[0], d[1], d[2], t[0], t[1], t[2]))
}

pub fn date_for_input(exif: &str) -> String {
    let (date, time) = exif.split_once(' ').unwrap_or((exif, ""));
    let date = date.replace(':', "-");
    let time = time.strip_suffix(":00").unwrap_or(time);
    format!("{date} {time}").trim().to_owned()
}

fn clean(text: &str) -> String {
    text.replace(['\t', '\n', '\r', '\0'], " ").trim().to_owned()
}

// ---- helper side (runs in the child process) ----------------------------------------------

/// Entry point of `aco-images --exif <command> <path…>`; returns the exit code.
pub fn run_helper(args: &[String]) -> i32 {
    let result = match args {
        [command, path] if command == "read" => read_here(Path::new(path)),
        [command, path] if command == "write" => write_here(Path::new(path)).map(|()| String::new()),
        [command, path] if command == "strip-location" => {
            change_here(Path::new(path), strip_location).map(|()| String::new())
        }
        [command, path] if command == "strip-all" => strip_all_here(Path::new(path)).map(|()| String::new()),
        [command, source, target] if command == "copy" => {
            copy_here(Path::new(source), Path::new(target)).map(|()| String::new())
        }
        _ => Err("usage: aco-images --exif read|write|strip-location|strip-all PATH | copy SRC DST".into()),
    };
    match result {
        Ok(text) => {
            print!("{text}");
            0
        }
        Err(message) => {
            eprintln!("{message}");
            1
        }
    }
}

fn load(path: &Path) -> Result<(Vec<u8>, FileExtension), String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let kind = FileExtension::auto_detect(&mut Cursor::new(&bytes)).ok_or("no metadata in this format")?;
    Ok((bytes, kind))
}

fn number(values: &[uR64]) -> Option<f64> {
    let v = values.first()?;
    (v.denominator != 0).then(|| v.nominator as f64 / v.denominator as f64)
}

fn degrees(values: &[uR64]) -> Option<f64> {
    let parts: Vec<f64> = values
        .iter()
        .map(|v| (v.denominator != 0).then(|| v.nominator as f64 / v.denominator as f64))
        .collect::<Option<_>>()?;
    match parts.as_slice() {
        [d, m, s, ..] => Some(d + m / 60.0 + s / 3600.0),
        [d, m] => Some(d + m / 60.0),
        [d] => Some(*d),
        [] => None,
    }
}

fn read_here(path: &Path) -> Result<String, String> {
    let (bytes, kind) = load(path)?;
    let mut out = BTreeMap::new();
    out.insert("writable", "1".to_owned());
    let Ok(meta) = Metadata::new_from_vec(&bytes, kind) else {
        return Ok("writable\t1\n".to_owned());
    };
    let (mut lat, mut lat_ref, mut lon, mut lon_ref) = (None, "N".to_owned(), None, "E".to_owned());
    let (mut alt, mut below) = (None, false);
    let text = |s: &String| clean(s.trim_matches('\0'));
    for tag in &meta {
        let entry: Option<(&'static str, String)> = match tag {
            ExifTag::Make(s) => Some(("make", text(s))),
            ExifTag::Model(s) => Some(("model", text(s))),
            ExifTag::LensModel(s) => Some(("lens", text(s))),
            ExifTag::Software(s) => Some(("software", text(s))),
            ExifTag::ImageDescription(s) => Some(("description", text(s))),
            ExifTag::Artist(s) => Some(("artist", text(s))),
            ExifTag::Copyright(s) => Some(("copyright", text(s))),
            ExifTag::DateTimeOriginal(s) => Some(("taken", text(s))),
            ExifTag::ExposureTime(v) => number(v).map(|t| ("exposure", t.to_string())),
            ExifTag::FNumber(v) => number(v).map(|f| ("fnumber", format!("{f:.1}"))),
            ExifTag::FocalLength(v) => number(v).map(|f| ("focal", format!("{f:.0}"))),
            ExifTag::ISO(v) => v.first().map(|iso| ("iso", iso.to_string())),
            ExifTag::FocalLengthIn35mmFormat(v) => {
                v.first().filter(|f| **f > 0).map(|f| ("focal35", f.to_string()))
            }
            ExifTag::Flash(v) => v.first().map(|flash| ("flash", (flash & 1).to_string())),
            ExifTag::Orientation(v) => v.first().map(|o| ("orientation", o.to_string())),
            ExifTag::GPSLatitude(v) => {
                lat = degrees(v);
                None
            }
            ExifTag::GPSLongitude(v) => {
                lon = degrees(v);
                None
            }
            ExifTag::GPSLatitudeRef(s) => {
                lat_ref = text(s);
                None
            }
            ExifTag::GPSLongitudeRef(s) => {
                lon_ref = text(s);
                None
            }
            ExifTag::GPSAltitude(v) => {
                alt = number(v);
                None
            }
            ExifTag::GPSAltitudeRef(v) => {
                below = v.first() == Some(&1);
                None
            }
            _ => None,
        };
        if let Some((key, value)) = entry {
            out.insert(key, value);
        }
    }
    if let (Some(lat), Some(lon)) = (lat, lon) {
        let lat = if lat_ref.starts_with('S') { -lat } else { lat };
        let lon = if lon_ref.starts_with('W') { -lon } else { lon };
        if lat.is_finite() && lon.is_finite() && lat.abs() <= 90.0 && lon.abs() <= 180.0 {
            out.insert("lat", format!("{lat:.6}"));
            out.insert("lon", format!("{lon:.6}"));
            if let Some(alt) = alt.filter(|a| a.is_finite()) {
                out.insert("alt", format!("{:.0}", if below { -alt } else { alt }));
            }
        }
    }
    Ok(out.into_iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| format!("{k}\t{v}\n")).collect())
}

/// Write `bytes` next to `path` and rename over it, keeping its permissions.
/// A symlink is followed, so the link stays and its target changes.
fn replace(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let real: PathBuf = std::fs::canonicalize(path).map_err(|e| e.to_string())?;
    let permissions = std::fs::metadata(&real).map_err(|e| e.to_string())?.permissions();
    let name = real.file_name().ok_or("no file name")?.to_string_lossy().into_owned();
    let part = real.with_file_name(format!(".{name}.part"));
    let written = (|| {
        let mut file = std::fs::File::create(&part)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        std::fs::set_permissions(&part, permissions)?;
        std::fs::rename(&part, &real)
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&part);
        return Err(e.to_string());
    }
    Ok(())
}

fn change_here(path: &Path, change: impl FnOnce(&mut Metadata)) -> Result<(), String> {
    let (mut bytes, kind) = load(path)?;
    let mut meta = Metadata::new_from_vec(&bytes, kind).map_err(|e| e.to_string())?;
    change(&mut meta);
    meta.write_to_vec(&mut bytes, kind).map_err(|e| e.to_string())?;
    replace(path, &bytes)
}

fn write_here(path: &Path) -> Result<(), String> {
    let mut changes = Vec::new();
    for line in std::io::stdin().lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        if let Some((key, value)) = line.split_once('\t') {
            changes.push((key.to_owned(), clean(value)));
        }
    }
    change_here(path, |meta| {
        for (key, value) in changes {
            let tag = match key.as_str() {
                "description" => ExifTag::ImageDescription(value.clone()),
                "artist" => ExifTag::Artist(value.clone()),
                "copyright" => ExifTag::Copyright(value.clone()),
                "taken" => ExifTag::DateTimeOriginal(value.clone()),
                _ => continue,
            };
            meta.remove_tag(tag.clone());
            if !value.is_empty() {
                meta.set_tag(tag);
            }
        }
    })
}

fn strip_location(meta: &mut Metadata) {
    // GPS tags are 0x0000 – 0x001f; then the pointer to the GPS block.
    for hex in 0x0000..=0x001f_u16 {
        meta.remove_tag_by_hex_group(hex, ExifTagGroup::GPS);
    }
    meta.remove_tag(ExifTag::GPSInfo(Vec::new()));
}

fn orientation(meta: &Metadata) -> Option<u16> {
    meta.get_tag(&ExifTag::Orientation(Vec::new())).find_map(|tag| match tag {
        ExifTag::Orientation(v) => v.first().copied(),
        _ => None,
    })
}

fn strip_all_here(path: &Path) -> Result<(), String> {
    let (mut bytes, kind) = load(path)?;
    let turned = Metadata::new_from_vec(&bytes, kind).ok().as_ref().and_then(orientation).filter(|o| *o != 1);
    Metadata::clear_metadata(&mut bytes, kind).map_err(|e| e.to_string())?;
    if let Some(o) = turned {
        let mut meta = Metadata::new();
        meta.set_tag(ExifTag::Orientation(vec![o]));
        meta.write_to_vec(&mut bytes, kind).map_err(|e| e.to_string())?;
    }
    replace(path, &bytes)
}

fn copy_here(source: &Path, target: &Path) -> Result<(), String> {
    let (source_bytes, source_kind) = load(source)?;
    let mut meta = Metadata::new_from_vec(&source_bytes, source_kind).map_err(|e| e.to_string())?;
    meta.set_tag(ExifTag::Orientation(vec![1]));
    // Stale after rotating or cropping: the embedded thumbnail and the pixel sizes.
    meta.remove_tag(ExifTag::ThumbnailOffset(Vec::new(), Vec::new()));
    meta.remove_tag(ExifTag::ThumbnailLength(Vec::new()));
    meta.remove_tag_by_hex_group(0xa002, ExifTagGroup::EXIF);
    meta.remove_tag_by_hex_group(0xa003, ExifTagGroup::EXIF);
    let (mut bytes, kind) = load(target)?;
    meta.write_to_vec(&mut bytes, kind).map_err(|e| e.to_string())?;
    replace(target, &bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_round_trip() {
        assert_eq!(date_from_input("2024-06-01 14:30").as_deref(), Some("2024:06:01 14:30:00"));
        assert_eq!(date_from_input("2024-06-01").as_deref(), Some("2024:06:01 00:00:00"));
        assert_eq!(date_from_input("2024-13-01 10:00"), None);
        assert_eq!(date_from_input("yesterday"), None);
        assert_eq!(date_for_input("2024:06:01 14:30:00"), "2024-06-01 14:30");
    }

    #[test]
    fn gps_degrees() {
        let r = |n, d| uR64 { nominator: n, denominator: d };
        let v = [r(48, 1), r(8, 1), r(1350, 100)];
        assert!((degrees(&v).unwrap() - 48.13708).abs() < 1e-4);
        assert_eq!(degrees(&[r(1, 0)]), None);
    }
}
