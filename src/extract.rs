//! Archive extraction, ported from `extract.go` + `archive.go`.
//!
//! The compressed asset is held in memory. Archive entries are read in one
//! streaming pass, and only the files that are chosen are read into memory.
//! `extract` returns Go's `(single, candidates, explanation)` triple: a directly
//! chosen file, or the candidate list plus the exact error text from `extract.go`.

use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use crate::error::{msg, Error, Result};

/// A file chosen from an archive, ready to be written to disk.
#[derive(Clone, Debug)]
pub struct ExtractedFile {
    /// The name to extract to (after [`rename`]).
    pub name: String,
    /// The name inside the archive.
    pub archive_name: String,
    /// Raw permission bits from the archive.
    pub mode: u32,
    /// True when this entry is a directory (its subtree is materialized on write).
    pub is_dir: bool,
    /// File contents (empty for directories).
    pub data: Vec<u8>,
    /// Directory subtree (relative paths) for a directory entry.
    pub children: Vec<Child>,
}

/// One entry of a directory's subtree.
#[derive(Clone, Debug)]
pub struct Child {
    pub rel: String,
    pub mode: u32,
    pub is_dir: bool,
    pub link: Option<(String, bool)>, // (target, is_symlink)
    pub data: Vec<u8>,
}

impl ExtractedFile {
    /// The mode to write the file with (exec bits added for executables).
    pub fn mode(&self) -> u32 {
        mode_from(&self.name, self.mode)
    }

    /// Write to `to` (`"-"` writes to stdout; a directory is materialized).
    pub fn write(&self, to: &str) -> Result<()> {
        if self.is_dir {
            return self.write_dir(to);
        }
        write_file(&self.data, Path::new(to), self.mode())
    }

    fn write_dir(&self, to: &str) -> Result<()> {
        std::fs::create_dir_all(to)?;
        let root = std::fs::canonicalize(to)?;
        // `(link path, link target, is_symlink)`, created after the files they point to.
        let mut links: Vec<(PathBuf, PathBuf, bool)> = Vec::new();
        for c in &self.children {
            let Some(rel) = relative_path(&c.rel) else {
                return Err(unsafe_path(&c.rel));
            };
            if rel.as_os_str().is_empty() {
                continue;
            }
            let newname = root.join(&rel);
            if c.is_dir {
                std::fs::create_dir_all(&newname)?;
            } else if let Some((target, sym)) = &c.link {
                // A symlink target is relative to the link's directory, as the
                // kernel resolves it; a tar hard-link target is archive-relative.
                let resolved = if *sym {
                    let base = newname.parent().unwrap_or(Path::new("."));
                    resolve(&base.join(target))
                } else {
                    strip_dir(target, &self.archive_name)
                        .and_then(|rel| relative_path(&rel))
                        .map(|rel| root.join(rel))
                };
                match resolved {
                    Some(t) if t.starts_with(&root) => links.push((
                        newname,
                        if *sym {
                            PathBuf::from(target.clone())
                        } else {
                            t
                        },
                        *sym,
                    )),
                    _ => return Err(unsafe_link(target)),
                }
            } else {
                write_file(&c.data, &newname, mode_from(&c.rel, c.mode))?;
            }
        }
        for (newname, target, sym) in links {
            let _ = std::fs::remove_file(&newname);
            if let Some(parent) = newname.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            #[cfg(unix)]
            {
                if sym {
                    // Keep the archive's relative target so the tree stays movable.
                    std::os::unix::fs::symlink(&target, &newname)?;
                } else {
                    std::fs::hard_link(&target, &newname)?;
                }
            }
            #[cfg(not(unix))]
            {
                let _ = (target, sym);
            }
        }
        Ok(())
    }
}

/// Selects a file from an archive: `(direct, possible)`.
pub trait Chooser {
    fn choose(&self, name: &str, is_dir: bool, mode: u32) -> (bool, bool);
    /// Human-readable form used in error messages (matches Go's `String()`).
    fn describe(&self) -> String;
}

/// Selects the executable named `tool` (or `tool.exe` / `tool.appimage`).
pub struct BinaryChooser {
    pub tool: String,
}

impl Chooser for BinaryChooser {
    fn choose(&self, name: &str, is_dir: bool, mode: u32) -> (bool, bool) {
        if is_dir {
            return (false, false);
        }
        let base = basename(name);
        let fmatch = base == self.tool
            || base == format!("{}.exe", self.tool)
            || base == format!("{}.appimage", self.tool);
        let possible = is_exec(name, mode);
        (fmatch && possible, possible)
    }

    fn describe(&self) -> String {
        format!("exe `{}`", self.tool)
    }
}

/// Selects files matching a glob expression.
pub struct GlobChooser {
    pub expr: String,
    g: glob::Pattern,
    all: bool,
}

impl GlobChooser {
    pub fn new(expr: &str) -> Result<Self> {
        let g = glob::Pattern::new(expr).map_err(|e| msg(e.to_string()))?;
        Ok(GlobChooser {
            expr: expr.to_string(),
            g,
            all: expr == "*" || expr == "/",
        })
    }
}

impl Chooser for GlobChooser {
    fn choose(&self, name: &str, _is_dir: bool, _mode: u32) -> (bool, bool) {
        if self.all {
            return (true, true);
        }
        let n = name.trim_end_matches('/');
        let opts = glob::MatchOptions {
            case_sensitive: true,
            require_literal_separator: true,
            require_literal_leading_dot: false,
        };
        (
            false,
            self.g.matches_with(basename(n), opts) || self.g.matches_with(n, opts),
        )
    }

    fn describe(&self) -> String {
        format!("`{}`", self.expr)
    }
}

fn basename(name: &str) -> &str {
    let n = name.trim_end_matches('/');
    n.rsplit('/').next().unwrap_or(n)
}

/// `name` relative to the archive directory `dir`: `None` unless `name` is a
/// strict child of `dir`.
fn strip_dir(name: &str, dir: &str) -> Option<String> {
    name.strip_prefix(dir.trim_end_matches('/'))?
        .strip_prefix('/')
        .map(|rest| rest.trim_start_matches('/').to_string())
}

/// A strictly relative path made of normal components only: `None` for an
/// absolute path, a drive prefix, or any `..`.
fn relative_path(rel: &str) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for c in Path::new(rel).components() {
        match c {
            Component::Normal(c) => out.push(c),
            Component::CurDir => {}
            _ => return None,
        }
    }
    Some(out)
}

/// Lexically resolve `.` and `..`; `None` when `..` climbs above the root.
fn resolve(path: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::ParentDir => {
                if !out.pop() {
                    return None;
                }
            }
            Component::CurDir => {}
            c => out.push(c.as_os_str()),
        }
    }
    Some(out)
}

fn unsafe_path(path: &str) -> Error {
    msg(format!("extract: refusing to write unsafe path `{}`", path))
}

fn unsafe_link(target: &str) -> Error {
    msg(format!(
        "extract: refusing to create link to `{}` outside the output directory",
        target
    ))
}

/// True if the file is definitely not an executable (`.deb`, `.1`, `.txt`).
pub fn is_definitely_not_exec(file: &str) -> bool {
    file.ends_with(".deb") || file.ends_with(".1") || file.ends_with(".txt")
}

/// True if the file should be treated as an executable.
pub fn is_exec(file: &str, mode: u32) -> bool {
    if is_definitely_not_exec(file) {
        return false;
    }
    file.ends_with(".exe")
        || file.ends_with(".appimage")
        || !file.contains('.')
        || (mode & 0o111) != 0
}

/// Apply executable bits when the file is (or should be) an executable.
fn mode_from(file: &str, mode: u32) -> u32 {
    if is_exec(file, mode) {
        mode | 0o111
    } else {
        mode
    }
}

/// Rename `file` to an appropriate executable name (`nameguess` for bare names).
pub fn rename(file: &str, nameguess: &str) -> String {
    if is_definitely_not_exec(file) {
        return file.to_string();
    }
    if let Some(s) = file.strip_suffix(".appimage") {
        s.to_string()
    } else if file.ends_with(".exe") {
        file.to_string()
    } else {
        nameguess.to_string()
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Normal,
    Dir,
    Link,
    Symlink,
}

struct Entry {
    name: String,
    link_name: String,
    mode: u32,
    kind: Kind,
}

enum Format {
    TarGz,
    TarBz2,
    TarXz,
    TarZst,
    Tar,
    Zip,
    Single,
}

fn format_of(name: &str) -> Format {
    if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        Format::TarGz
    } else if name.ends_with(".tar.bz2") || name.ends_with(".tbz") {
        Format::TarBz2
    } else if name.ends_with(".tar.xz") || name.ends_with(".txz") {
        Format::TarXz
    } else if name.ends_with(".tar.zst") {
        Format::TarZst
    } else if name.ends_with(".tar") {
        Format::Tar
    } else if name.ends_with(".zip") {
        Format::Zip
    } else {
        Format::Single
    }
}

/// Decompress a single-file asset into memory.
fn decompress_to_vec(name: &str, data: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let res = if name.ends_with(".gz") || name.ends_with(".tgz") {
        flate2::read::GzDecoder::new(data)
            .read_to_end(&mut out)
            .map(|_| ())
    } else if name.ends_with(".bz2") || name.ends_with(".tbz") {
        bzip2::read::BzDecoder::new(data)
            .read_to_end(&mut out)
            .map(|_| ())
    } else if name.ends_with(".xz") || name.ends_with(".txz") {
        liblzma::read::XzDecoder::new(data)
            .read_to_end(&mut out)
            .map(|_| ())
    } else if name.ends_with(".zst") {
        zstd::decode_all(data).map(|v| out = v)
    } else {
        out = data.to_vec();
        Ok(())
    };
    res.map_err(|e| msg(format!("extract: {}", e)))?;
    Ok(out)
}

/// A reader that decompresses the tar layer of `data` while it is read, so
/// the decompressed archive is never held in memory.
fn decompress_reader<'a>(name: &str, data: &'a [u8]) -> Result<Box<dyn Read + 'a>> {
    let reader: Box<dyn Read + 'a> = if name.ends_with(".gz") || name.ends_with(".tgz") {
        Box::new(flate2::read::GzDecoder::new(data))
    } else if name.ends_with(".bz2") || name.ends_with(".tbz") {
        Box::new(bzip2::read::BzDecoder::new(data))
    } else if name.ends_with(".xz") || name.ends_with(".txz") {
        Box::new(liblzma::read::XzDecoder::new(data))
    } else if name.ends_with(".zst") {
        Box::new(
            zstd::stream::read::Decoder::new(data).map_err(|e| msg(format!("extract: {}", e)))?,
        )
    } else {
        Box::new(data)
    };
    Ok(reader)
}

/// Offer the entries of a tar archive to `sel`, in archive order.
fn walk_tar(
    data: &[u8],
    filename: &str,
    sel: &mut Selection,
    chooser: &dyn Chooser,
    multiple: bool,
) -> Result<()> {
    let reader = decompress_reader(filename, data)?;
    let mut ar = tar::Archive::new(reader);
    let entries = ar.entries().map_err(|e| msg(format!("extract: {}", e)))?;
    for ent in entries {
        let mut ent = ent.map_err(|e| msg(format!("extract: {}", e)))?;
        let header = ent.header();
        let kind = match header.entry_type() {
            tar::EntryType::Regular | tar::EntryType::Continuous => Kind::Normal,
            tar::EntryType::Directory => Kind::Dir,
            tar::EntryType::Link => Kind::Link,
            tar::EntryType::Symlink => Kind::Symlink,
            _ => continue,
        };
        let name = ent
            .path()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        let link_name = ent
            .link_name()
            .ok()
            .flatten()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        let mode = header.mode().unwrap_or(0);
        sel.offer(
            Entry {
                name,
                link_name,
                mode,
                kind,
            },
            &mut || {
                let mut v = Vec::new();
                Read::read_to_end(&mut ent, &mut v).map_err(|e| msg(format!("extract: {}", e)))?;
                Ok(v)
            },
            chooser,
            multiple,
        )?;
        // A directory takes everything below it, so the pass goes on.
        if sel.direct.as_ref().is_some_and(|d| !d.is_dir) {
            break;
        }
    }
    Ok(())
}

/// Offer the entries of a zip archive to `sel`, in archive order.
fn walk_zip(data: &[u8], sel: &mut Selection, chooser: &dyn Chooser, multiple: bool) -> Result<()> {
    let mut ar = zip::ZipArchive::new(std::io::Cursor::new(data))
        .map_err(|e| msg(format!("extract: {}", e)))?;
    for i in 0..ar.len() {
        let mut f = ar.by_index(i).map_err(|e| msg(format!("extract: {}", e)))?;
        let name = f
            .name()
            .map_err(|e| msg(format!("extract: {}", e)))?
            .to_string();
        let is_dir = name.ends_with('/') || f.is_dir();
        let mode = f.unix_mode().unwrap_or(if is_dir { 0o755 } else { 0o644 });
        sel.offer(
            Entry {
                name,
                link_name: String::new(),
                mode,
                kind: if is_dir { Kind::Dir } else { Kind::Normal },
            },
            &mut || {
                let mut v = Vec::new();
                Read::read_to_end(&mut f, &mut v).map_err(|e| msg(format!("extract: {}", e)))?;
                Ok(v)
            },
            chooser,
            multiple,
        )?;
        if sel.direct.as_ref().is_some_and(|d| !d.is_dir) {
            break;
        }
    }
    Ok(())
}

/// What a pass over an archive has chosen so far.
#[derive(Default)]
struct Selection {
    /// The single file to extract, when the chooser named it directly.
    direct: Option<ExtractedFile>,
    /// Files that may be the one to extract; more than one needs a choice.
    candidates: Vec<ExtractedFile>,
}

impl Selection {
    /// Offer one archive entry. `data` reads the bytes of a regular file and
    /// is called only when the entry becomes part of the result.
    fn offer(
        &mut self,
        e: Entry,
        data: &mut dyn FnMut() -> Result<Vec<u8>>,
        chooser: &dyn Chooser,
        multiple: bool,
    ) -> Result<()> {
        // An entry below a directory that was chosen belongs to that
        // directory, and is not offered on its own.
        for dir in self.candidates.iter_mut().chain(self.direct.iter_mut()) {
            if !dir.is_dir || !e.name.starts_with(dir.archive_name.as_str()) {
                continue;
            }
            if let Some(rel) = strip_dir(&e.name, &dir.archive_name) {
                dir.children.push(Child {
                    rel,
                    mode: e.mode,
                    is_dir: e.kind == Kind::Dir,
                    link: matches!(e.kind, Kind::Link | Kind::Symlink)
                        .then(|| (e.link_name.clone(), e.kind == Kind::Symlink)),
                    data: if e.kind == Kind::Normal {
                        data()?
                    } else {
                        Vec::new()
                    },
                });
            }
            return Ok(());
        }
        let (direct, possible) = chooser.choose(&e.name, e.kind == Kind::Dir, e.mode);
        if !direct && !possible {
            return Ok(());
        }
        let name = rename(&e.name, &e.name);
        let ef = ExtractedFile {
            name,
            archive_name: e.name,
            mode: e.mode,
            is_dir: e.kind == Kind::Dir,
            data: if e.kind == Kind::Normal {
                data()?
            } else {
                Vec::new()
            },
            children: Vec::new(),
        };
        if direct && !multiple {
            self.direct = Some(ef);
        } else {
            self.candidates.push(ef);
        }
        Ok(())
    }

    /// The result of the pass: `(single, candidates, explanation)`.
    fn finish(
        self,
        chooser: &dyn Chooser,
    ) -> (Option<ExtractedFile>, Vec<ExtractedFile>, Option<Error>) {
        if let Some(direct) = self.direct {
            return (Some(direct), vec![], None);
        }
        let mut candidates = self.candidates;
        if candidates.len() == 1 {
            return (Some(candidates.remove(0)), vec![], None);
        } else if candidates.is_empty() {
            return (
                None,
                vec![],
                Some(msg(format!(
                    "target {} not found in archive",
                    chooser.describe()
                ))),
            );
        }
        let n = candidates.len();
        (
            None,
            candidates,
            Some(msg(format!(
                "{} candidates for target {} found",
                n,
                chooser.describe()
            ))),
        )
    }
}

/// Extract the chosen file from `data`. `filename` drives format dispatch,
/// `tool` names the extracted binary for single-file assets. Returns
/// `(single, candidates, explanation)`; see the module docs.
///
/// The archive is read in one pass. Only the files that end up in the result
/// are read into memory; the rest of the archive is decompressed and skipped.
pub fn extract(
    data: &[u8],
    filename: &str,
    tool: &str,
    chooser: &dyn Chooser,
    multiple: bool,
) -> (Option<ExtractedFile>, Vec<ExtractedFile>, Option<Error>) {
    let tool = if tool.is_empty() { filename } else { tool };
    if let Format::Single = format_of(filename) {
        return match decompress_to_vec(filename, data) {
            Ok(d) => {
                let name = rename(filename, tool);
                (
                    Some(ExtractedFile {
                        name,
                        archive_name: filename.to_string(),
                        mode: 0o666,
                        is_dir: false,
                        data: d,
                        children: Vec::new(),
                    }),
                    vec![],
                    None,
                )
            }
            Err(e) => (None, vec![], Some(e)),
        };
    }

    let mut sel = Selection::default();
    let walked = if let Format::Zip = format_of(filename) {
        walk_zip(data, &mut sel, chooser, multiple)
    } else {
        walk_tar(data, filename, &mut sel, chooser, multiple)
    };
    if let Err(err) = walked {
        return (None, vec![], Some(err));
    }
    sel.finish(chooser)
}

fn write_file(data: &[u8], to: &Path, mode: u32) -> Result<()> {
    if to == Path::new("-") {
        std::io::stdout().write_all(data)?;
        return Ok(());
    }
    let _ = std::fs::remove_file(to);
    if let Some(parent) = to.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let mut f = std::fs::File::create(to)?;
    f.write_all(data)?;
    drop(f);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(to, std::fs::Permissions::from_mode(mode))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tar_bytes(files: &[(&str, u32, &[u8])]) -> Vec<u8> {
        let mut b = tar::Builder::new(Vec::new());
        for (name, mode, data) in files {
            let mut h = tar::Header::new_gnu();
            h.set_size(data.len() as u64);
            h.set_mode(*mode);
            h.set_cksum();
            b.append_data(&mut h, name, *data).unwrap();
        }
        b.into_inner().unwrap()
    }

    fn gz(data: &[u8]) -> Vec<u8> {
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        e.write_all(data).unwrap();
        e.finish().unwrap()
    }
    fn bz(data: &[u8]) -> Vec<u8> {
        let mut e = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::default());
        e.write_all(data).unwrap();
        e.finish().unwrap()
    }
    fn xz(data: &[u8]) -> Vec<u8> {
        let mut e = liblzma::write::XzEncoder::new(Vec::new(), 6);
        e.write_all(data).unwrap();
        e.finish().unwrap()
    }
    fn zs(data: &[u8]) -> Vec<u8> {
        zstd::encode_all(data, 0).unwrap()
    }
    fn zip_bytes(files: &[(&str, u32, &[u8])]) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, mode, data) in files {
            let opts = zip::write::SimpleFileOptions::default().unix_permissions(*mode);
            w.start_file(*name, opts).unwrap();
            w.write_all(data).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    fn two_files() -> Vec<(&'static str, u32, &'static [u8])> {
        vec![
            ("tool", 0o755, b"binary".as_slice()),
            ("README.md", 0o644, b"readme".as_slice()),
        ]
    }

    #[test]
    fn tar_gz_binary_chooser() {
        let files = two_files();
        let data = gz(&tar_bytes(&files));
        let chooser = BinaryChooser {
            tool: "tool".into(),
        };
        let (single, cands, err) = extract(&data, "x.tar.gz", "tool", &chooser, false);
        assert!(err.is_none());
        assert!(cands.is_empty());
        let f = single.unwrap();
        assert_eq!(f.name, "tool");
        assert_eq!(f.data, b"binary");
        assert_ne!(f.mode() & 0o111, 0, "exec bits set");
    }

    #[test]
    fn tar_gz_glob_chooser() {
        let files = two_files();
        let data = gz(&tar_bytes(&files));
        let chooser = GlobChooser::new("README.md").unwrap();
        let (single, _, err) = extract(&data, "x.tar.gz", "tool", &chooser, false);
        assert!(err.is_none());
        assert_eq!(single.unwrap().name, "README.md");
    }

    #[test]
    fn zip_multiple_candidates_error() {
        let files = vec![
            ("a.exe", 0o755, b"a".as_slice()),
            ("tool.exe", 0o755, b"b".as_slice()),
        ];
        let data = zip_bytes(&files);
        let chooser = BinaryChooser {
            tool: "tool".into(),
        };
        // Two .exe files are both "possible"; tool.exe is a direct match.
        let (single, _, _) = extract(&data, "x.zip", "tool", &chooser, false);
        // tool.exe is a direct match -> returned immediately.
        assert_eq!(single.unwrap().name, "tool.exe");

        // With a tool that matches nothing directly, both executables are candidates.
        let chooser = BinaryChooser {
            tool: "nope".into(),
        };
        let (single, cands, err) = extract(&data, "x.zip", "nope", &chooser, false);
        assert!(single.is_none());
        assert_eq!(cands.len(), 2);
        let s = err.unwrap().to_string();
        assert!(s.contains("2 candidates for target"), "error: {}", s);
    }

    #[test]
    fn single_file_gz() {
        let data = gz(b"hello");
        let chooser = BinaryChooser {
            tool: "tool".into(),
        };
        let (single, _, err) = extract(&data, "tool.gz", "tool", &chooser, false);
        assert!(err.is_none());
        assert_eq!(single.unwrap().data, b"hello");
    }

    #[test]
    fn all_tar_variants_and_single() {
        let files = two_files();
        let tar = tar_bytes(&files);
        let cases: Vec<(&str, Vec<u8>)> = vec![
            ("x.tar.gz", gz(&tar)),
            ("x.tar.bz2", bz(&tar)),
            ("x.tar.xz", xz(&tar)),
            ("x.tar.zst", zs(&tar)),
            ("x.tar", tar.clone()),
        ];
        for (name, data) in cases {
            let chooser = BinaryChooser {
                tool: "tool".into(),
            };
            let (single, cands, err) = extract(&data, name, "tool", &chooser, false);
            assert!(err.is_none(), "{}: {:?}", name, err.map(|e| e.to_string()));
            assert!(cands.is_empty(), "{}", name);
            let f = single.unwrap();
            assert_eq!(f.name, "tool", "{}", name);
            assert_eq!(f.data, b"binary", "{}", name);
            assert_ne!(f.mode() & 0o111, 0, "{} exec bits", name);
        }
    }

    #[test]
    fn not_found_in_archive() {
        let data = gz(&tar_bytes(&[("README.md", 0o644, b"x".as_slice())]));
        let chooser = BinaryChooser {
            tool: "tool".into(),
        };
        let (single, cands, err) = extract(&data, "x.tar.gz", "tool", &chooser, false);
        assert!(single.is_none());
        assert!(cands.is_empty());
        let s = err.unwrap().to_string();
        assert!(s.contains("not found in archive"), "error: {}", s);
    }

    /// A tar entry for `tar_entries`: `(name, kind, mode, data, link target)`.
    type TarEntry<'a> = (&'a str, tar::EntryType, u32, &'a [u8], &'a str);

    /// Tar with explicit entry types.
    fn tar_entries(entries: &[TarEntry]) -> Vec<u8> {
        let mut b = tar::Builder::new(Vec::new());
        for (name, kind, mode, data, link) in entries {
            let mut h = tar::Header::new_gnu();
            h.set_entry_type(*kind);
            h.set_mode(*mode);
            h.set_size(data.len() as u64);
            // Raw name write: the builder refuses `..`, which is exactly what these tests need.
            h.as_gnu_mut().unwrap().name[..name.len()].copy_from_slice(name.as_bytes());
            if !link.is_empty() {
                h.set_link_name(link).unwrap();
            }
            h.set_cksum();
            b.append(&h, *data).unwrap();
        }
        b.into_inner().unwrap()
    }

    /// Extract the `dist` directory from `entries` and materialize it at `to`.
    fn write_dist(entries: &[TarEntry], to: &Path) -> Result<()> {
        let data = tar_entries(entries);
        let chooser = GlobChooser::new("*").unwrap();
        let (single, _, err) = extract(&data, "x.tar", "tool", &chooser, false);
        assert!(err.is_none(), "{:?}", err.map(|e| e.to_string()));
        assert!(single.as_ref().unwrap().is_dir);
        single.unwrap().write(to.to_str().unwrap())
    }

    #[cfg(unix)]
    #[test]
    fn dir_glob_extracts_subtree_with_in_tree_links() {
        use tar::EntryType::{Directory, Link, Regular, Symlink};
        let out = tempfile::tempdir().unwrap();
        write_dist(
            &[
                ("dist", Directory, 0o755, b"", ""),
                ("dist/bin/tool", Regular, 0o755, b"binary", ""),
                ("dist/lib/lib.so", Regular, 0o644, b"lib", ""),
                ("dist/bin/tool-link", Link, 0o755, b"", "dist/bin/tool"),
                ("dist/bin/lib-link", Symlink, 0o777, b"", "../lib/lib.so"),
            ],
            &out.path().join("dist"),
        )
        .unwrap();
        let base = out.path().join("dist");
        assert_eq!(std::fs::read(base.join("bin/tool")).unwrap(), b"binary");
        assert_eq!(
            std::fs::read(base.join("bin/tool-link")).unwrap(),
            b"binary",
            "hard link resolves to the in-tree file"
        );
        assert_eq!(
            std::fs::read_link(base.join("bin/lib-link")).unwrap(),
            Path::new("../lib/lib.so")
        );
        assert_eq!(std::fs::read(base.join("bin/lib-link")).unwrap(), b"lib");
    }

    #[cfg(unix)]
    #[test]
    fn dir_glob_rejects_escaping_children_and_links() {
        use tar::EntryType::{Directory, Link, Regular, Symlink};
        let outside_dir = tempfile::tempdir().unwrap();
        let marker = outside_dir.path().join("marker");
        std::fs::write(&marker, b"outside").unwrap();
        let outside = marker.to_str().unwrap();
        let dist = [("dist", Directory, 0o755, b"".as_slice(), "")];
        let climbing = [
            dist[0],
            (
                "dist/sub/../../marker",
                Regular,
                0o644,
                b"pwned".as_slice(),
                "",
            ),
        ];
        let absolute_symlink = [
            dist[0],
            ("dist/link", Symlink, 0o777, b"".as_slice(), outside),
        ];
        let relative_symlink = [
            dist[0],
            (
                "dist/link",
                Symlink,
                0o777,
                b"".as_slice(),
                "../../etc/passwd",
            ),
        ];
        let hard_link = [
            dist[0],
            ("dist/link", Link, 0o644, b"".as_slice(), "../marker"),
        ];
        let cases: [(&str, &[TarEntry]); 4] = [
            ("child path climbing out", &climbing),
            ("absolute symlink target", &absolute_symlink),
            ("relative symlink target climbing out", &relative_symlink),
            ("hard link target outside the directory", &hard_link),
        ];
        for (what, entries) in cases {
            // `dist` sits inside `out`, so `dist/sub/../../marker` would land at `out/marker`.
            let out = tempfile::tempdir().unwrap();
            let err = write_dist(entries, &out.path().join("dist"))
                .err()
                .unwrap_or_else(|| panic!("{}: extraction should have been refused", what));
            let msg = err.to_string();
            assert!(msg.contains("refusing"), "{}: {}", what, msg);
            assert!(
                !out.path().join("marker").exists(),
                "{}: nothing may be written outside the extracted directory",
                what
            );
            assert!(!out.path().join("dist/link").exists(), "{}: link", what);
        }
        assert_eq!(std::fs::read(&marker).unwrap(), b"outside");
    }
}
