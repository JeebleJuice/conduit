use crate::models::{NodeData, Workflow, WorkflowEdge, WorkflowNode};
use serde_json::Value;
use std::{
    collections::HashMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

pub(crate) fn smart_organizer_workflow() -> Workflow {
    Workflow {
        id: "smart-download-organizer-v2".into(),
        name: "Smart download organizer".into(),
        enabled: true,
        permissions: vec![
            "~/Downloads".into(),
            "~/Documents".into(),
            "~/Pictures".into(),
            "~/Videos".into(),
            "~/Music".into(),
            "~/Programs".into(),
        ],
        nodes: vec![
            WorkflowNode {
                id: "smart-trigger".into(),
                data: NodeData {
                    label: "Download completed".into(),
                    kind: "trigger".into(),
                    node_type: "folder_changed".into(),
                    config: HashMap::from([("path".into(), Value::String("~/Downloads".into()))]),
                },
            },
            WorkflowNode {
                id: "smart-sort".into(),
                data: NodeData {
                    label: "Classify and move".into(),
                    kind: "action".into(),
                    node_type: "organize_downloads".into(),
                    config: HashMap::from([
                        ("documentsRoot".into(), Value::String("~/Documents".into())),
                        ("picturesRoot".into(), Value::String("~/Pictures".into())),
                        ("videosRoot".into(), Value::String("~/Videos".into())),
                        ("musicRoot".into(), Value::String("~/Music".into())),
                        ("archivesRoot".into(), Value::String("~/Documents/Archives".into())),
                        ("softwareRoot".into(), Value::String("~/Programs".into())),
                        ("romsRoot".into(), Value::String("~/Programs/Roms".into())),
                        ("ps2Root".into(), Value::String("~/Programs/PS2".into())),
                        ("ps4Root".into(), Value::String("~/Programs/PS4".into())),
                        ("maxFiles".into(), Value::from(50)),
                    ]),
                },
            },
            WorkflowNode {
                id: "smart-notify".into(),
                data: NodeData {
                    label: "Sorting complete".into(),
                    kind: "action".into(),
                    node_type: "notification".into(),
                    config: HashMap::from([(
                        "message".into(),
                        Value::String("New downloads were organized".into()),
                    )]),
                },
            },
        ],
        edges: vec![
            WorkflowEdge { source: "smart-trigger".into(), target: "smart-sort".into() },
            WorkflowEdge { source: "smart-sort".into(), target: "smart-notify".into() },
        ],
    }
}
use zip::ZipArchive;

const SAMPLE_LIMIT: u64 = 256 * 1024;
const ROM_ARCHIVE_LIMIT: u64 = 100 * 1024 * 1024 * 1024;
const ISO_SAMPLE_LIMIT: usize = 2 * 1024 * 1024;
const STANDARD_ARCHIVE_ENTRY_LIMIT: usize = 10_000;
const WII_U_ARCHIVE_ENTRY_LIMIT: usize = 100_000;

#[derive(Debug, PartialEq)]
pub(crate) enum Organization {
    Move(PathBuf),
    ExtractRom(PathBuf),
    ExtractPackage(PathBuf),
}

pub(crate) fn is_incomplete_download(source: &Path) -> bool {
    if source.is_dir() {
        return !(is_wii_u_layout(source) || multipart_first_volume(source).is_some())
            || !directory_is_settled(source, Duration::from_secs(30));
    }
    if is_multipart_first_volume(source) {
        return source.parent().is_none_or(|parent| !directory_is_settled(parent, Duration::from_secs(30)));
    }
    matches!(extension(source).as_str(), "part" | "crdownload" | "download" | "tmp")
        || source.metadata().map(|metadata| metadata.len() == 0).unwrap_or(true)
}

pub(crate) fn has_organizable_directory(folder: &Path) -> bool {
    fs::read_dir(folder)
        .ok()
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .any(|entry| {
            entry.path().is_dir()
                && (is_wii_u_layout(&entry.path()) || multipart_first_volume(&entry.path()).is_some())
        })
}

pub(crate) fn candidate_path(path: PathBuf) -> PathBuf {
    if path.is_dir() {
        multipart_first_volume(&path).unwrap_or(path)
    } else {
        path
    }
}

pub(crate) fn organization(source: &Path, node: &WorkflowNode) -> Result<Option<Organization>, String> {
    if source.is_dir() {
        return if is_wii_u_layout(source) {
            Ok(Some(Organization::Move(root(node, "romsRoot", "~/Programs/Roms")?.join("Wii U"))))
        } else {
            Ok(None)
        };
    }
    let extension = extension(source);
    if is_incomplete_download(source) {
        return Ok(None);
    }

    if extension == "pkg" {
        return Ok(Some(Organization::Move(root(node, "ps4Root", "~/Programs/PS4")?)));
    }
    if let Some(console) = direct_rom_console(source, &extension) {
        let destination = console_destination(node, console)?;
        return Ok(Some(Organization::Move(destination)));
    }
    if matches!(extension.as_str(), "zip" | "7z" | "rar") {
        let entries = archive_entries(source)?;
        if entries.iter().any(|entry| {
            Path::new(entry)
                .extension()
                .is_some_and(|value| value.to_string_lossy().eq_ignore_ascii_case("pkg"))
        }) {
            return Ok(Some(Organization::ExtractPackage(root(node, "ps4Root", "~/Programs/PS4")?)));
        }
        if let Some(console) = rom_archive_console(source, &entries) {
            return Ok(Some(Organization::ExtractRom(console_destination(node, console)?)));
        }
    }

    destination(source, node).map(|destination| destination.map(Organization::Move))
}

fn console_destination(node: &WorkflowNode, console: &str) -> Result<PathBuf, String> {
    if console == "PS2" {
        root(node, "ps2Root", "~/Programs/PS2")
    } else {
        Ok(root(node, "romsRoot", "~/Programs/Roms")?.join(console))
    }
}

fn is_wii_u_layout(root: &Path) -> bool {
    ["code", "content", "meta"].iter().all(|name| {
        fs::read_dir(root).ok().into_iter().flatten().filter_map(Result::ok).any(|entry| {
            entry.path().is_dir() && entry.file_name().to_string_lossy().eq_ignore_ascii_case(name)
        })
    })
}

fn multipart_first_volume(root: &Path) -> Option<PathBuf> {
    fs::read_dir(root)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.is_file() && is_multipart_first_volume(path))
}

fn is_multipart_first_volume(path: &Path) -> bool {
    path.file_name()
        .map(|name| name.to_string_lossy().to_ascii_lowercase().ends_with(".part01.rar"))
        .unwrap_or(false)
}

fn multipart_volumes(source: &Path) -> Vec<PathBuf> {
    let Some(file_name) = source.file_name().map(|name| name.to_string_lossy().to_ascii_lowercase()) else {
        return vec![source.to_path_buf()];
    };
    let Some(prefix) = file_name.strip_suffix("part01.rar") else {
        return vec![source.to_path_buf()];
    };
    let mut volumes: Vec<PathBuf> = source
        .parent()
        .and_then(|parent| fs::read_dir(parent).ok())
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            let name = path.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
            name.starts_with(prefix)
                && name.strip_prefix(prefix).is_some_and(|suffix| {
                    suffix.starts_with("part")
                        && suffix.ends_with(".rar")
                        && suffix[4..suffix.len() - 4].chars().all(|character| character.is_ascii_digit())
                })
        })
        .collect();
    volumes.sort();
    volumes
}

fn directory_is_settled(root: &Path, quiet_for: Duration) -> bool {
    let mut directories = vec![root.to_path_buf()];
    let mut newest = None;
    let mut entries_seen = 0_usize;
    while let Some(directory) = directories.pop() {
        let Ok(entries) = fs::read_dir(directory) else { return false };
        for entry in entries.flatten() {
            entries_seen += 1;
            if entries_seen > 200_000 {
                return false;
            }
            let path = entry.path();
            let Ok(metadata) = path.symlink_metadata() else { return false };
            if metadata.file_type().is_symlink() {
                return false;
            }
            if metadata.is_dir() {
                directories.push(path);
            } else if let Ok(modified) = metadata.modified() {
                newest = Some(newest.map_or(modified, |current: std::time::SystemTime| current.max(modified)));
            }
        }
    }
    newest
        .and_then(|modified| modified.elapsed().ok())
        .is_some_and(|elapsed| elapsed >= quiet_for)
}

pub(crate) fn destination(source: &Path, node: &WorkflowNode) -> Result<Option<PathBuf>, String> {
    let extension = extension(source);
    if matches!(extension.as_str(), "part" | "crdownload" | "download" | "tmp") {
        return Ok(None);
    }

    let name = source.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    let mime = infer::get_from_path(source)
        .map_err(|error| format!("Cannot inspect {}: {error}", source.display()))?
        .map(|kind| kind.mime_type().to_owned());
    let document_like = matches!(
        extension.as_str(),
        "pdf" | "doc" | "docx" | "odt" | "rtf" | "txt" | "md" | "csv" | "xls" | "xlsx" | "ods" | "ppt" | "pptx" | "odp"
    ) || mime.as_deref() == Some("application/pdf");

    if document_like {
        let content = bounded_content(source, &extension);
        let has_cv_token = name.split(|character: char| !character.is_alphanumeric()).any(|part| part == "cv");
        let career_filename_terms = [
            "curriculum vitae",
            "resume",
            "résumé",
            "job application",
            "application",
            "jobansøgning",
            "cover letter",
            "ansøgning til",
            "ansøgning",
        ];
        let career_content_terms = [
            "curriculum vitae",
            "resume",
            "résumé",
            "job application",
            "jobansøgning",
            "cover letter",
            "ansøgning til",
            "dear hiring team",
            "application for the",
            "applying for the",
        ];
        let finance_terms = [
            "invoice",
            "faktura",
            "receipt",
            "kvittering",
            "bank statement",
            "kontoudtog",
            "årsopgørelse",
            "tax statement",
        ];

        // A descriptive filename is stronger evidence than a passing word in the
        // document body. CVs often describe billing systems and invoices, while
        // invoices can mention applications or employment.
        if has_cv_token || contains_any_term(&name, &career_filename_terms) {
            return Ok(Some(root(node, "documentsRoot", "~/Documents")?.join("Career")));
        }
        if contains_any_term(&name, &finance_terms) {
            return Ok(Some(root(node, "documentsRoot", "~/Documents")?.join("Finance")));
        }
        if contains_any_term(&name, &["assignment", "lecture notes", "syllabus", "exam", "opgave", "forelæsning", "pensum", "eksamen"]) {
            return Ok(Some(root(node, "documentsRoot", "~/Documents")?.join("Study")));
        }
        if contains_any_term(&name, &["boarding pass", "flight booking", "hotel booking", "itinerary", "rejseplan", "flybillet", "hotelreservation"]) {
            return Ok(Some(root(node, "documentsRoot", "~/Documents")?.join("Travel")));
        }

        // Within document content, prefer a specific career-document marker over
        // incidental business vocabulary such as "invoice" or "faktura".
        if contains_any_term(&content, &career_content_terms) {
            return Ok(Some(root(node, "documentsRoot", "~/Documents")?.join("Career")));
        }
        if contains_any_term(&content, &finance_terms) {
            return Ok(Some(root(node, "documentsRoot", "~/Documents")?.join("Finance")));
        }
        if contains_any_term(&content, &["assignment", "lecture notes", "syllabus", "exam", "opgave", "forelæsning", "pensum", "eksamen"]) {
            return Ok(Some(root(node, "documentsRoot", "~/Documents")?.join("Study")));
        }
        if contains_any_term(&content, &["boarding pass", "flight booking", "hotel booking", "itinerary", "rejseplan", "flybillet", "hotelreservation"]) {
            return Ok(Some(root(node, "documentsRoot", "~/Documents")?.join("Travel")));
        }
    }

    let category = if name.contains("screenshot") || name.contains("skærmbillede") {
        ("picturesRoot", "~/Pictures", "Screenshots")
    } else if mime.as_deref().is_some_and(|value| value.starts_with("image/"))
        || matches!(extension.as_str(), "jpg" | "jpeg" | "png" | "gif" | "webp" | "heic" | "heif" | "svg" | "raw" | "dng" | "tif" | "tiff" | "bmp")
    {
        ("picturesRoot", "~/Pictures", "Images")
    } else if mime.as_deref().is_some_and(|value| value.starts_with("video/"))
        || matches!(extension.as_str(), "mp4" | "mkv" | "mov" | "webm" | "avi" | "m4v")
    {
        ("videosRoot", "~/Videos", "")
    } else if mime.as_deref().is_some_and(|value| value.starts_with("audio/"))
        || matches!(extension.as_str(), "mp3" | "flac" | "wav" | "m4a" | "ogg" | "opus" | "aac")
    {
        ("musicRoot", "~/Music", "")
    } else if mime.as_deref().is_some_and(|value| matches!(value, "application/zip" | "application/gzip" | "application/x-rar-compressed" | "application/x-7z-compressed"))
        || matches!(extension.as_str(), "zip" | "7z" | "rar" | "tar" | "gz" | "bz2" | "xz" | "zst")
    {
        ("archivesRoot", "~/Documents/Archives", "")
    } else if mime.as_deref() == Some("application/vnd.microsoft.portable-executable")
        || matches!(extension.as_str(), "rpm" | "deb" | "appimage" | "msi" | "exe" | "dmg" | "pkg" | "flatpakref")
    {
        ("softwareRoot", "~/Programs", "")
    } else if matches!(extension.as_str(), "xls" | "xlsx" | "ods" | "csv") {
        ("documentsRoot", "~/Documents", "Spreadsheets")
    } else if matches!(extension.as_str(), "ppt" | "pptx" | "odp") {
        ("documentsRoot", "~/Documents", "Presentations")
    } else if matches!(extension.as_str(), "epub" | "mobi" | "azw" | "azw3") {
        ("documentsRoot", "~/Documents", "Ebooks")
    } else if extension == "pdf" || mime.as_deref() == Some("application/pdf") {
        ("documentsRoot", "~/Documents", "PDFs")
    } else if matches!(extension.as_str(), "doc" | "docx" | "odt" | "rtf" | "txt" | "md") {
        ("documentsRoot", "~/Documents", "Text")
    } else {
        return Ok(None);
    };

    let mut directory = root(node, category.0, category.1)?;
    if !category.2.is_empty() {
        directory.push(category.2);
    }
    Ok(Some(directory))
}

fn extension(path: &Path) -> String {
    path.extension()
        .map(|value| value.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

fn direct_rom_console(source: &Path, extension: &str) -> Option<&'static str> {
    match extension {
        "nes" => Some("NES"),
        "sfc" | "smc" => Some("SNES"),
        "n64" | "v64" | "z64" => Some("N64"),
        "gcm" => Some("GameCube"),
        "wbfs" | "wad" => Some("Wii"),
        "wux" | "wud" | "wua" | "rpx" => Some("Wii U"),
        "cue" | "chd" | "pbp" => Some("PS1"),
        "bin" if source.with_extension("cue").exists() => Some("PS1"),
        "iso" => iso_console(&file_prefix(source, ISO_SAMPLE_LIMIT)),
        _ => None,
    }
}

fn rom_archive_console(source: &Path, entries: &[String]) -> Option<&'static str> {
    let has_cue = entries.iter().any(|entry| extension(Path::new(entry)) == "cue");
    if has_wii_u_archive_layout(entries) {
        return Some("Wii U");
    }
    for entry in entries {
        let entry_extension = extension(Path::new(entry));
        let console = match entry_extension.as_str() {
            "nes" => Some("NES"),
            "sfc" | "smc" => Some("SNES"),
            "n64" | "v64" | "z64" => Some("N64"),
            "gcm" => Some("GameCube"),
            "wbfs" | "wad" => Some("Wii"),
            "wux" | "wud" | "wua" | "rpx" => Some("Wii U"),
            "cue" | "chd" | "pbp" => Some("PS1"),
            "bin" if has_cue => Some("PS1"),
            "iso" => iso_console(&archive_entry_prefix(source, entry, ISO_SAMPLE_LIMIT)),
            _ => None,
        };
        if console.is_some() {
            return console;
        }
    }
    None
}

fn iso_console(sample: &[u8]) -> Option<&'static str> {
    disc_console(sample).or_else(|| is_ps2_iso(sample).then_some("PS2"))
}

fn is_ps2_iso(sample: &[u8]) -> bool {
    contains_bytes(sample, b"SYSTEM.CNF")
        && (contains_bytes(sample, b"PLAYSTATION2 DVD-ROM FILE SET") || contains_bytes(sample, b"BOOT2 = cdrom0"))
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|window| window == needle)
}

fn disc_console(prefix: &[u8]) -> Option<&'static str> {
    if prefix.get(0x1c..0x20) == Some(&0xc2339f3d_u32.to_be_bytes()) {
        Some("GameCube")
    } else if prefix.get(0x18..0x1c) == Some(&0x5d1c9ea3_u32.to_be_bytes()) {
        Some("Wii")
    } else {
        None
    }
}

fn file_prefix(path: &Path, limit: usize) -> Vec<u8> {
    let Ok(file) = fs::File::open(path) else { return Vec::new() };
    let mut bytes = Vec::new();
    let _ = file.take(limit as u64).read_to_end(&mut bytes);
    bytes
}

fn archive_entries(source: &Path) -> Result<Vec<String>, String> {
    if let Ok(file) = fs::File::open(source) {
        if let Ok(mut archive) = ZipArchive::new(file) {
            if archive.len() > WII_U_ARCHIVE_ENTRY_LIMIT {
                return Err("Download archive exceeded the 100,000 entry safety limit".into());
            }
            let mut entries = Vec::new();
            let mut total = 0_u64;
            for index in 0..archive.len() {
                // Listing must not require Rust's ZIP decoder to support the entry's
                // compression method. Extraction can fall back to 7z below.
                let entry = archive.by_index_raw(index).map_err(|error| error.to_string())?;
                total = total.saturating_add(entry.size());
                if total > ROM_ARCHIVE_LIMIT {
                    return Err("Download archive exceeded the 100 GB extraction safety limit".into());
                }
                validate_relative_path(Path::new(entry.name()))?;
                entries.push(entry.name().to_owned());
            }
            archive_entry_limit(&entries)?;
            return Ok(entries);
        }
    }

    let output = Command::new("7z")
        .args(["l", "-slt", "-ba", "--"])
        .arg(source)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("Cannot inspect {} with 7z: {error}", source.display()))?;
    if !output.status.success() && extension(source) == "rar" {
        return lsar_entries(source);
    }
    if !output.status.success() {
        return Err(format!(
            "Cannot inspect {} as a completed archive: {}",
            source.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let listing = String::from_utf8_lossy(&output.stdout);
    let entries: Vec<String> = listing
        .lines()
        .filter_map(|line| line.strip_prefix("Path = ").map(str::to_owned))
        .collect();
    for entry in &entries {
        validate_relative_path(Path::new(entry))?;
    }
    let total = listing
        .lines()
        .filter_map(|line| line.strip_prefix("Size = "))
        .filter_map(|size| size.parse::<u64>().ok())
        .fold(0_u64, u64::saturating_add);
    if total > ROM_ARCHIVE_LIMIT {
        return Err("Download archive exceeded the 100 GB extraction safety limit".into());
    }
    archive_entry_limit(&entries)?;
    Ok(entries)
}

fn lsar_entries(source: &Path) -> Result<Vec<String>, String> {
    let output = Command::new("lsar")
        .args(["-json", "--"])
        .arg(source)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("Cannot inspect {} with lsar: {error}", source.display()))?;
    if !output.status.success() {
        return Err(format!(
            "Cannot inspect {} as a completed RAR archive: {}",
            source.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let listing: serde_json::Value = serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("Cannot read the RAR listing for {}: {error}", source.display()))?;
    let contents = listing
        .get("lsarContents")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| format!("RAR listing for {} has no contents", source.display()))?;
    if contents.len() > WII_U_ARCHIVE_ENTRY_LIMIT {
        return Err("Download archive exceeded the 100,000 entry safety limit".into());
    }
    let mut entries = Vec::with_capacity(contents.len());
    let mut total = 0_u64;
    for entry in contents {
        let Some(name) = entry.get("XADFileName").and_then(serde_json::Value::as_str) else { continue };
        validate_relative_path(Path::new(name))?;
        total = total.saturating_add(entry.get("XADFileSize").and_then(serde_json::Value::as_u64).unwrap_or_default());
        if total > ROM_ARCHIVE_LIMIT {
            return Err("Download archive exceeded the 100 GB extraction safety limit".into());
        }
        entries.push(name.to_owned());
    }
    archive_entry_limit(&entries)?;
    Ok(entries)
}

fn has_wii_u_archive_layout(entries: &[String]) -> bool {
    ["code", "content", "meta"].iter().all(|expected| {
        entries.iter().any(|entry| {
            Path::new(entry).components().any(|component| {
                component.as_os_str().to_string_lossy().eq_ignore_ascii_case(expected)
            })
        })
    })
}

fn archive_entry_limit(entries: &[String]) -> Result<usize, String> {
    let limit = if has_wii_u_archive_layout(entries) {
        WII_U_ARCHIVE_ENTRY_LIMIT
    } else {
        STANDARD_ARCHIVE_ENTRY_LIMIT
    };
    if entries.len() > limit {
        let message = if limit == STANDARD_ARCHIVE_ENTRY_LIMIT {
            "Download archive exceeded the 10,000 entry safety limit; only recognized Wii U code/content/meta archives may contain more entries"
        } else {
            "Download archive exceeded the 100,000 entry safety limit for Wii U archives"
        };
        Err(message.into())
    } else {
        Ok(limit)
    }
}

fn archive_entry_prefix(source: &Path, entry_name: &str, limit: usize) -> Vec<u8> {
    if let Ok(file) = fs::File::open(source) {
        if let Ok(mut archive) = ZipArchive::new(file) {
            if let Ok(entry) = archive.by_name(entry_name) {
                let mut bytes = Vec::new();
                let _ = entry.take(limit as u64).read_to_end(&mut bytes);
                return bytes;
            }
        }
    }
    let Ok(mut child) = Command::new("7z")
        .args(["x", "-so", "--"])
        .arg(source)
        .arg(entry_name)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return Vec::new();
    };
    let mut bytes = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        let _ = stdout.take(limit as u64).read_to_end(&mut bytes);
    }
    let _ = child.kill();
    let _ = child.wait();
    bytes
}

fn validate_relative_path(path: &Path) -> Result<(), String> {
    if path.is_absolute()
        || path.components().any(|component| {
            matches!(
                component,
                std::path::Component::ParentDir | std::path::Component::RootDir | std::path::Component::Prefix(_)
            )
        })
    {
        Err("Download archive contains an unsafe path".into())
    } else {
        Ok(())
    }
}

pub(crate) fn extract_rom_archive(source: &Path, destination: &Path) -> Result<(), String> {
    extract_download_archive(source, destination, false)
}

pub(crate) fn extract_package_archive(source: &Path, destination: &Path) -> Result<(), String> {
    extract_download_archive(source, destination, true)
}

fn extract_download_archive(source: &Path, destination: &Path, flatten: bool) -> Result<(), String> {
    let entries = archive_entries(source)?;
    let entry_limit = archive_entry_limit(&entries)?;
    let parent = destination.parent().ok_or("ROM destination has no parent folder")?;
    fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    fs::create_dir_all(destination).map_err(|error| error.to_string())?;
    let staging = parent.join(format!(".conduit-rom-extract-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&staging).map_err(|error| error.to_string())?;

    let extraction = extract_archive_to(source, &staging).and_then(|_| {
        validate_extracted_tree(&staging, entry_limit)?;
        normalize_single_wii_u_disc_name(source, &staging)?;
        if flatten {
            let mut files = recursive_extracted_files(&staging)?;
            files.sort();
            for file in files {
                let target = collision_safe(destination.join(file.file_name().ok_or("An extracted file has no filename")?));
                fs::rename(file, target).map_err(|error| error.to_string())?;
            }
        } else {
            let entries = fs::read_dir(&staging).map_err(|error| error.to_string())?;
            for entry in entries {
                let entry = entry.map_err(|error| error.to_string())?;
                let target = collision_safe(destination.join(entry.file_name()));
                fs::rename(entry.path(), target).map_err(|error| error.to_string())?;
            }
        }
        for volume in multipart_volumes(source) {
            fs::remove_file(&volume).map_err(|error| {
                format!("Archive contents were extracted, but {} could not be deleted: {error}", volume.display())
            })?;
        }
        Ok(())
    });
    let _ = fs::remove_dir_all(&staging);
    extraction
}

fn normalize_single_wii_u_disc_name(source: &Path, staging: &Path) -> Result<(), String> {
    if is_multipart_first_volume(source) {
        return Ok(());
    }
    let discs: Vec<PathBuf> = recursive_extracted_files(staging)?
        .into_iter()
        .filter(|path| matches!(extension(path).as_str(), "wud" | "wux" | "wua"))
        .collect();
    let [disc] = discs.as_slice() else { return Ok(()) };
    let Some(archive_name) = source.file_stem().filter(|name| !name.is_empty()) else { return Ok(()) };
    let Some(disc_extension) = disc.extension() else { return Ok(()) };
    let destination = disc.with_file_name(archive_name).with_extension(disc_extension);
    if destination != *disc {
        fs::rename(disc, collision_safe(destination)).map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn extract_archive_to(source: &Path, destination: &Path) -> Result<(), String> {
    if let Ok(file) = fs::File::open(source) {
        if let Ok(mut archive) = ZipArchive::new(file) {
            let mut native_supported = true;
            for index in 0..archive.len() {
                let mut entry = match archive.by_index(index) {
                    Ok(entry) => entry,
                    Err(zip::result::ZipError::UnsupportedArchive(_)) => {
                        native_supported = false;
                        break;
                    }
                    Err(error) => return Err(error.to_string()),
                };
                let relative = entry.enclosed_name().ok_or("Download archive contains an unsafe path")?;
                let output = destination.join(relative);
                if entry.is_dir() {
                    fs::create_dir_all(output).map_err(|error| error.to_string())?;
                } else {
                    if let Some(parent) = output.parent() {
                        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
                    }
                    let mut file = fs::File::create(output).map_err(|error| error.to_string())?;
                    std::io::copy(&mut entry, &mut file).map_err(|error| error.to_string())?;
                }
            }
            if native_supported {
                return Ok(());
            }
        }
    }
    if extension(source) == "rar" {
        let output = Command::new("unar")
            .args(["-quiet", "-force-overwrite", "-no-directory", "-output-directory"])
            .arg(destination)
            .arg("--")
            .arg(source)
            .stdin(Stdio::null())
            .output()
            .map_err(|error| format!("Cannot extract {} with unar: {error}", source.display()))?;
        return if output.status.success() {
            Ok(())
        } else {
            Err(format!("unar extraction failed: {}", String::from_utf8_lossy(&output.stderr).trim()))
        };
    }
    let output = Command::new("7z")
        .arg("x")
        .arg("-y")
        .arg(format!("-o{}", destination.display()))
        .arg("--")
        .arg(source)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("Cannot extract {} with 7z: {error}", source.display()))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!("7z extraction failed: {}", String::from_utf8_lossy(&output.stderr).trim()))
    }
}

fn recursive_extracted_files(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut directories = vec![root.to_path_buf()];
    let mut files = Vec::new();
    while let Some(directory) = directories.pop() {
        for entry in fs::read_dir(directory).map_err(|error| error.to_string())? {
            let entry = entry.map_err(|error| error.to_string())?;
            if entry.file_type().map_err(|error| error.to_string())?.is_dir() {
                directories.push(entry.path());
            } else {
                files.push(entry.path());
            }
        }
    }
    Ok(files)
}

fn validate_extracted_tree(root: &Path, entry_limit: usize) -> Result<(), String> {
    let mut pending = vec![root.to_path_buf()];
    let mut count = 0_usize;
    let mut total = 0_u64;
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(directory).map_err(|error| error.to_string())? {
            let entry = entry.map_err(|error| error.to_string())?;
            let metadata = entry.path().symlink_metadata().map_err(|error| error.to_string())?;
            if metadata.file_type().is_symlink() {
                return Err("Download archive contains a symbolic link".into());
            }
            count += 1;
            if count > entry_limit {
                return Err(format!("Download archive exceeded the {entry_limit} entry safety limit"));
            }
            if metadata.is_dir() {
                pending.push(entry.path());
            } else {
                total = total.saturating_add(metadata.len());
                if total > ROM_ARCHIVE_LIMIT {
                    return Err("Download archive exceeded the 100 GB extraction safety limit".into());
                }
            }
        }
    }
    Ok(())
}

fn collision_safe(destination: PathBuf) -> PathBuf {
    if !destination.exists() {
        return destination;
    }
    let stem = destination.file_stem().unwrap_or_default().to_string_lossy();
    let extension = destination.extension().map(|value| value.to_string_lossy().into_owned());
    for number in 2..10_000 {
        let name = match &extension {
            Some(extension) => format!("{stem}-{number}.{extension}"),
            None => format!("{stem}-{number}"),
        };
        let candidate = destination.with_file_name(name);
        if !candidate.exists() {
            return candidate;
        }
    }
    destination
}

fn root(node: &WorkflowNode, key: &str, fallback: &str) -> Result<PathBuf, String> {
    let raw = node
        .data
        .config
        .get(key)
        .and_then(serde_json::Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .unwrap_or(fallback);
    if raw == "~" {
        return dirs::home_dir().ok_or_else(|| "Home directory is unavailable".into());
    }
    if let Some(rest) = raw.strip_prefix("~/") {
        return dirs::home_dir()
            .map(|home| home.join(rest))
            .ok_or_else(|| "Home directory is unavailable".into());
    }
    Ok(PathBuf::from(raw))
}

fn contains_any_term(text: &str, terms: &[&str]) -> bool {
    let lowercase = text.to_lowercase();
    terms.iter().any(|term| {
        lowercase.match_indices(term).any(|(start, matched)| {
            let before_is_boundary = lowercase[..start]
                .chars()
                .next_back()
                .is_none_or(|character| !character.is_alphanumeric());
            let end = start + matched.len();
            let after_is_boundary = lowercase[end..]
                .chars()
                .next()
                .is_none_or(|character| !character.is_alphanumeric());
            before_is_boundary && after_is_boundary
        })
    })
}

fn bounded_content(path: &Path, extension: &str) -> String {
    if extension == "pdf" {
        if let Ok(output) = Command::new("pdftotext")
            .args(["-f", "1", "-l", "3", "-nopgbrk"])
            .arg(path)
            .arg("-")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        {
            if output.status.success() {
                return String::from_utf8_lossy(&output.stdout[..output.stdout.len().min(SAMPLE_LIMIT as usize)]).into_owned();
            }
        }
    }
    if matches!(extension, "docx" | "xlsx" | "pptx") {
        if let Ok(file) = fs::File::open(path) {
            if let Ok(mut archive) = ZipArchive::new(file) {
                let mut text = String::new();
                for index in 0..archive.len().min(200) {
                    let Ok(entry) = archive.by_index(index) else { continue };
                    let name = entry.name().to_owned();
                    let relevant = name == "word/document.xml"
                        || name == "xl/sharedStrings.xml"
                        || (name.starts_with("ppt/slides/slide") && name.ends_with(".xml"));
                    if relevant {
                        let remaining = SAMPLE_LIMIT.saturating_sub(text.len() as u64);
                        if remaining == 0 {
                            break;
                        }
                        let _ = entry.take(remaining).read_to_string(&mut text);
                    }
                }
                return text;
            }
        }
    }
    let Ok(file) = fs::File::open(path) else { return String::new() };
    let mut bytes = Vec::new();
    let _ = file.take(SAMPLE_LIMIT).read_to_end(&mut bytes);
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{NodeData, WorkflowNode};
    use serde_json::Value;
    use std::collections::HashMap;
    use std::io::Write;
    use zip::{write::SimpleFileOptions, ZipWriter};

    fn node(root: &Path) -> WorkflowNode {
        WorkflowNode {
            id: "organizer".into(),
            data: NodeData {
                label: "Organize".into(),
                kind: "action".into(),
                node_type: "organize_downloads".into(),
                config: HashMap::from([
                    ("documentsRoot".into(), Value::String(root.join("Documents").display().to_string())),
                    ("picturesRoot".into(), Value::String(root.join("Pictures").display().to_string())),
                    ("romsRoot".into(), Value::String(root.join("Programs/Roms").display().to_string())),
                    ("ps4Root".into(), Value::String(root.join("Programs/PS4").display().to_string())),
                    ("ps2Root".into(), Value::String(root.join("Programs/PS2").display().to_string())),
                ]),
            },
        }
    }

    #[test]
    fn routes_document_content_before_generic_type() {
        let root = std::env::temp_dir().join(format!("conduit-download-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let source = root.join("document.txt");
        fs::write(&source, "Invoice 4821 for services").unwrap();
        assert_eq!(destination(&source, &node(&root)).unwrap(), Some(root.join("Documents/Finance")));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn career_filename_wins_over_incidental_finance_content() {
        let root = std::env::temp_dir().join(format!("conduit-career-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        for filename in ["CV - BornFiber.txt", "Ansøgning - BornFiber.txt"] {
            let source = root.join(filename);
            fs::write(&source, "Billing events must not create an extra ordre eller faktura.").unwrap();
            assert_eq!(destination(&source, &node(&root)).unwrap(), Some(root.join("Documents/Career")));
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn career_content_wins_over_incidental_finance_content() {
        let root = std::env::temp_dir().join(format!("conduit-career-content-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let source = root.join("document.txt");
        fs::write(&source, "Cover letter for a developer role that includes invoice automation.").unwrap();
        assert_eq!(destination(&source, &node(&root)).unwrap(), Some(root.join("Documents/Career")));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn english_application_filename_is_career_and_example_is_not_an_exam() {
        let root = std::env::temp_dir().join(format!("conduit-application-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let source = root.join("Application - Data Engineer IoT Lakehouse - English.txt");
        fs::write(
            &source,
            "Application for the Data Engineer position. The closest example is a research platform.",
        )
        .unwrap();
        assert_eq!(destination(&source, &node(&root)).unwrap(), Some(root.join("Documents/Career")));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn study_terms_require_word_boundaries() {
        assert!(!contains_any_term("The closest example is Market Lab.", &["exam"]));
        assert!(contains_any_term("Final exam notes", &["exam"]));
    }

    #[test]
    fn detects_image_content_with_an_unknown_extension() {
        let root = std::env::temp_dir().join(format!("conduit-image-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let source = root.join("download.bin");
        fs::write(&source, [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0]).unwrap();
        assert_eq!(destination(&source, &node(&root)).unwrap(), Some(root.join("Pictures/Images")));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn ignores_partial_browser_downloads() {
        let root = std::env::temp_dir().join(format!("conduit-partial-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let source = root.join("video.mp4.part");
        fs::write(&source, b"partial").unwrap();
        assert_eq!(destination(&source, &node(&root)).unwrap(), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn leaves_unrecognized_files_in_downloads() {
        let root = std::env::temp_dir().join(format!("conduit-unknown-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let source = root.join("mystery.unknown-format");
        fs::write(&source, b"unrecognized data").unwrap();
        assert_eq!(destination(&source, &node(&root)).unwrap(), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn routes_ps4_packages_to_the_ps4_folder() {
        let root = std::env::temp_dir().join(format!("conduit-pkg-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let source = root.join("game.pkg");
        fs::write(&source, b"package").unwrap();
        assert_eq!(
            organization(&source, &node(&root)).unwrap(),
            Some(Organization::Move(root.join("Programs/PS4")))
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn extracts_a_snes_archive_and_deletes_it_after_success() {
        let root = std::env::temp_dir().join(format!("conduit-rom-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let source = root.join("game.zip");
        let file = fs::File::create(&source).unwrap();
        let mut archive = ZipWriter::new(file);
        archive.start_file("Game/game.sfc", SimpleFileOptions::default()).unwrap();
        archive.write_all(b"rom").unwrap();
        archive.finish().unwrap();

        let destination = root.join("Programs/Roms/SNES");
        assert_eq!(
            organization(&source, &node(&root)).unwrap(),
            Some(Organization::ExtractRom(destination.clone()))
        );
        extract_rom_archive(&source, &destination).unwrap();
        assert!(destination.join("Game/game.sfc").is_file());
        assert!(!source.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn recognizes_and_extracts_a_wii_u_wux_archive() {
        let root = std::env::temp_dir().join(format!("conduit-wii-u-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let source = root.join("Wind Waker HD.zip");
        let file = fs::File::create(&source).unwrap();
        let mut archive = ZipWriter::new(file);
        archive.start_file("Wind Waker HD.wux", SimpleFileOptions::default()).unwrap();
        archive.write_all(b"wii u disc image").unwrap();
        archive.finish().unwrap();

        let destination = root.join("Programs/Roms/Wii U");
        assert_eq!(
            organization(&source, &node(&root)).unwrap(),
            Some(Organization::ExtractRom(destination.clone()))
        );
        extract_rom_archive(&source, &destination).unwrap();
        assert!(destination.join("Wind Waker HD.wux").is_file());
        assert!(!source.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn names_a_single_wii_u_disc_after_its_descriptive_archive() {
        let root = std::env::temp_dir().join(format!("conduit-wii-u-name-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let source = root.join("Super Mario 3D World.zip");
        let file = fs::File::create(&source).unwrap();
        let mut archive = ZipWriter::new(file);
        archive.start_file("pwr-sm3dw.wud", SimpleFileOptions::default()).unwrap();
        archive.write_all(b"disc image").unwrap();
        archive.finish().unwrap();

        let destination = root.join("Programs/Roms/Wii U");
        extract_rom_archive(&source, &destination).unwrap();
        assert!(destination.join("Super Mario 3D World.wud").is_file());
        assert!(!destination.join("pwr-sm3dw.wud").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn recognizes_and_extracts_a_ps2_iso_archive() {
        let root = std::env::temp_dir().join(format!("conduit-ps2-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let source = root.join("Harry Potter.7z.zip");
        let file = fs::File::create(&source).unwrap();
        let mut archive = ZipWriter::new(file);
        archive.start_file("Harry Potter.iso", SimpleFileOptions::default()).unwrap();
        let mut iso_sample = vec![0_u8; 600_000];
        iso_sample[534_837..534_847].copy_from_slice(b"SYSTEM.CNF");
        let marker = b"PLAYSTATION2 DVD-ROM FILE SET";
        iso_sample[545_073..545_073 + marker.len()].copy_from_slice(marker);
        archive.write_all(&iso_sample).unwrap();
        archive.finish().unwrap();

        let destination = root.join("Programs/PS2");
        assert_eq!(
            organization(&source, &node(&root)).unwrap(),
            Some(Organization::ExtractRom(destination.clone()))
        );
        extract_rom_archive(&source, &destination).unwrap();
        assert!(destination.join("Harry Potter.iso").is_file());
        assert!(!source.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn recognizes_a_wii_u_extracted_game_layout() {
        let root = std::env::temp_dir().join(format!("conduit-wii-u-layout-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let source = root.join("Wii U game.zip");
        let file = fs::File::create(&source).unwrap();
        let mut archive = ZipWriter::new(file);
        for entry in ["Game/code/game.rpx", "Game/content/data.bin", "Game/meta/meta.xml"] {
            archive.start_file(entry, SimpleFileOptions::default()).unwrap();
            archive.write_all(b"data").unwrap();
        }
        archive.finish().unwrap();

        assert_eq!(
            organization(&source, &node(&root)).unwrap(),
            Some(Organization::ExtractRom(root.join("Programs/Roms/Wii U")))
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn permits_large_recognized_wii_u_archives() {
        let root = std::env::temp_dir().join(format!("conduit-large-wii-u-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let source = root.join("Breath of the Wild Update.zip");
        let file = fs::File::create(&source).unwrap();
        let mut archive = ZipWriter::new(file);
        let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for directory in ["Update/code/", "Update/content/", "Update/meta/"] {
            archive.add_directory(directory, options).unwrap();
        }
        for index in 0..STANDARD_ARCHIVE_ENTRY_LIMIT {
            archive.start_file(format!("Update/content/file-{index}.bin"), options).unwrap();
        }
        archive.finish().unwrap();

        assert_eq!(
            organization(&source, &node(&root)).unwrap(),
            Some(Organization::ExtractRom(root.join("Programs/Roms/Wii U")))
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn keeps_the_standard_limit_for_unrecognized_archives() {
        let entries: Vec<String> = (0..=STANDARD_ARCHIVE_ENTRY_LIMIT)
            .map(|index| format!("ordinary/file-{index}.bin"))
            .collect();
        assert!(archive_entry_limit(&entries).is_err());
    }

    #[test]
    fn extracts_packages_from_an_archive_into_the_ps4_root() {
        let root = std::env::temp_dir().join(format!("conduit-package-archive-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let source = root.join("theme.zip");
        let file = fs::File::create(&source).unwrap();
        let mut archive = ZipWriter::new(file);
        archive.start_file("Theme/Theme-1.pkg", SimpleFileOptions::default()).unwrap();
        archive.write_all(b"first package").unwrap();
        archive.start_file("Theme/Theme-2.pkg", SimpleFileOptions::default()).unwrap();
        archive.write_all(b"second package").unwrap();
        archive.start_file("Theme/cover.jpg", SimpleFileOptions::default()).unwrap();
        archive.write_all(b"cover").unwrap();
        archive.finish().unwrap();

        let destination = root.join("Programs/PS4");
        assert_eq!(
            organization(&source, &node(&root)).unwrap(),
            Some(Organization::ExtractPackage(destination.clone()))
        );
        extract_package_archive(&source, &destination).unwrap();
        assert_eq!(fs::read(destination.join("Theme-1.pkg")).unwrap(), b"first package");
        assert_eq!(fs::read(destination.join("Theme-2.pkg")).unwrap(), b"second package");
        assert_eq!(fs::read(destination.join("cover.jpg")).unwrap(), b"cover");
        assert!(!source.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn recognizes_a_loose_wii_u_game_directory_as_one_download() {
        let root = std::env::temp_dir().join(format!("conduit-loose-wii-u-test-{}", uuid::Uuid::new_v4()));
        let source = root.join("Tropical Freeze");
        for folder in ["code", "content", "meta"] {
            fs::create_dir_all(source.join(folder)).unwrap();
        }
        fs::write(source.join("code/game.rpx"), b"transferring").unwrap();

        assert_eq!(
            organization(&source, &node(&root)).unwrap(),
            Some(Organization::Move(root.join("Programs/Roms/Wii U")))
        );
        assert!(is_incomplete_download(&source), "a newly written directory must wait for its quiet period");
        assert!(has_organizable_directory(&root));
        fs::File::open(source.join("code/game.rpx"))
            .unwrap()
            .set_modified(std::time::SystemTime::now() - Duration::from_secs(31))
            .unwrap();
        assert!(!is_incomplete_download(&source), "the complete quiet directory should become ready");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn treats_a_settled_multipart_rar_folder_as_one_candidate() {
        let root = std::env::temp_dir().join(format!("conduit-multipart-test-{}", uuid::Uuid::new_v4()));
        let folder = root.join("Twilight Princess");
        fs::create_dir_all(&folder).unwrap();
        let first = folder.join("game.part01.rar");
        let second = folder.join("game.part02.rar");
        fs::write(&first, b"first").unwrap();
        fs::write(&second, b"second").unwrap();

        assert_eq!(candidate_path(folder.clone()), first);
        assert!(has_organizable_directory(&root));
        assert!(is_incomplete_download(&first));
        let settled = std::time::SystemTime::now() - Duration::from_secs(31);
        fs::File::open(&first).unwrap().set_modified(settled).unwrap();
        fs::File::open(&second).unwrap().set_modified(settled).unwrap();
        assert!(!is_incomplete_download(&first));
        assert_eq!(multipart_volumes(&first), vec![first, second]);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn zero_byte_browser_placeholders_are_left_alone() {
        let root = std::env::temp_dir().join(format!("conduit-placeholder-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let source = root.join("pending.pkg");
        fs::write(&source, []).unwrap();
        assert_eq!(organization(&source, &node(&root)).unwrap(), None);
        fs::remove_dir_all(root).unwrap();
    }
}
