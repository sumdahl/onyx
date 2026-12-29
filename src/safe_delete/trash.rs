//! SD-11: moving items to the trash, and back (specs/025-restore.md), following the FreeDesktop Trash spec, so a normal
//! file manager can restore them.

use std::ffi::CStr;
use std::fmt::Write as _;
use std::fs::File;
use std::io::{Read as _, Write as _};
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};

use rustix::fs::{
    AtFlags, Mode as FileMode, OFlags, RenameFlags, Uid, fstat, mkdirat, openat, renameat_with,
    stat, statat, unlinkat,
};
use rustix::io::Errno;

use super::oplog::OpLog;
use super::{
    Context, Execution, Identity, LIST, PlanRefused, WALK, canonical, entry_names, is_valid,
    open_dir_nofollow,
};

/// Gives up on finding a free name after this many suffixes.
const MAX_NAMES: u32 = 10_000;

/// Creates a `.trashinfo` only if the name is free, never through a symlink.
const NEW_INFO: OFlags = OFlags::CREATE
    .union(OFlags::EXCL)
    .union(OFlags::WRONLY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);

/// Every trash the user may have: `$XDG_DATA_HOME/Trash` for the home filesystem,
/// `$topdir/.Trash-$uid` on any other.
pub(super) struct Bins {
    home: PathBuf,
    uid: Uid,
}

/// An open trash directory.
pub(super) struct Bin {
    files: OwnedFd,
    info: OwnedFd,
}

impl Bins {
    pub(super) fn new(data_home: &Path, uid: Uid) -> Self {
        Self {
            home: canonical(data_home).join("Trash"),
            uid,
        }
    }

    /// The trash for an item on filesystem `dev` inside the canonical directory `parent`.
    /// In a dry run, `None` means the trash doesn't exist yet and would be created.
    /// `Err` means there is no usable trash.
    pub(super) fn open(
        &self,
        dev: u64,
        parent: &Path,
        execution: Execution,
    ) -> Result<Option<Bin>, Errno> {
        let root = if nearest_dev(&self.home) == Some(dev) {
            self.home.clone()
        } else {
            topdir(parent, dev).join(format!(".Trash-{}", self.uid.as_raw()))
        };
        Bin::open(&root, self.uid, execution)
    }
}

impl Bin {
    fn open(root: &Path, uid: Uid, execution: Execution) -> Result<Option<Self>, Errno> {
        let (Some(parent), Some(name)) = (root.parent(), root.file_name()) else {
            return Err(Errno::INVAL);
        };
        if execution == Execution::Live {
            std::fs::create_dir_all(parent)
                .map_err(|e| Errno::from_io_error(&e).unwrap_or(Errno::IO))?;
        }
        let parent = match open_dir_nofollow(parent) {
            Err(Errno::NOENT) => return Ok(None),
            other => other?,
        };
        let Some(bin) = open_or_create(&parent, name, execution)? else {
            return Ok(None);
        };
        // A trash someone else owns would hand them the user's files.
        if fstat(&bin)?.st_uid != uid.as_raw() {
            return Err(Errno::PERM);
        }
        let files = open_or_create(&bin, "files", execution)?;
        let info = open_or_create(&bin, "info", execution)?;
        Ok(files.zip(info).map(|(files, info)| Self { files, info }))
    }

    /// Moves `name` (inside `parent_fd`, at canonical `path`) into the trash. The info
    /// file is created first because `O_EXCL` reserves the name; the rename then never
    /// replaces anything, so a name taken in `files/` alone is also skipped.
    pub(super) fn put(&self, parent_fd: &OwnedFd, name: &str, path: &Path) -> Result<(), Errno> {
        let info = trash_info(path);
        for n in 1..=MAX_NAMES {
            let trashed = match n {
                1 => name.to_owned(),
                n => format!("{name}.{n}"),
            };
            let info_name = format!("{trashed}.trashinfo");
            let file = match openat(
                &self.info,
                &info_name,
                NEW_INFO,
                FileMode::RUSR | FileMode::WUSR,
            ) {
                Ok(fd) => File::from(fd),
                Err(Errno::EXIST) => continue,
                Err(errno) => return Err(errno),
            };
            let moved = write_all(file, &info).and_then(|()| {
                renameat_with(
                    parent_fd,
                    name,
                    &self.files,
                    &trashed,
                    RenameFlags::NOREPLACE,
                )
            });
            match moved {
                Ok(()) => return Ok(()),
                Err(errno) => {
                    // Best effort: a stray .trashinfo without its item is harmless.
                    let _ = unlinkat(&self.info, &info_name, AtFlags::empty());
                    if errno != Errno::EXIST {
                        return Err(errno);
                    }
                }
            }
        }
        Err(Errno::EXIST)
    }
}

/// Opens directory `name` in `dir`, creating it (mode 0700) in a live run.
fn open_or_create(
    dir: &OwnedFd,
    name: impl rustix::path::Arg + Copy,
    execution: Execution,
) -> Result<Option<OwnedFd>, Errno> {
    match openat(dir, name, WALK, FileMode::empty()) {
        Err(Errno::NOENT) if execution == Execution::DryRun => Ok(None),
        Err(Errno::NOENT) => {
            match mkdirat(dir, name, FileMode::RWXU) {
                Ok(()) | Err(Errno::EXIST) => {}
                Err(errno) => return Err(errno),
            }
            openat(dir, name, WALK, FileMode::empty()).map(Some)
        }
        other => other.map(Some),
    }
}

fn write_all(mut file: File, contents: &str) -> Result<(), Errno> {
    file.write_all(contents.as_bytes())
        .map_err(|e| Errno::from_io_error(&e).unwrap_or(Errno::IO))
}

/// The filesystem of `path`, or of its nearest existing ancestor.
fn nearest_dev(path: &Path) -> Option<u64> {
    path.ancestors()
        .find_map(|dir| stat(dir).ok())
        .map(|st| Identity::from(&st).dev)
}

/// The mount point holding the canonical directory `dir`: its highest ancestor on `dev`.
fn topdir(dir: &Path, dev: u64) -> &Path {
    dir.ancestors()
        .take_while(|up| stat(*up).is_ok_and(|st| Identity::from(&st).dev == dev))
        .last()
        .unwrap_or(dir)
}

fn trash_info(path: &Path) -> String {
    let date = jiff::Zoned::now().strftime("%Y-%m-%dT%H:%M:%S");
    format!(
        "[Trash Info]\nPath={}\nDeletionDate={date}\n",
        percent_encode(path.as_os_str().as_encoded_bytes())
    )
}

/// URL-encodes a path for `Path=`, keeping `/` and the unreserved characters.
fn percent_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &byte in bytes {
        if byte.is_ascii_alphanumeric() || b"/-_.~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// Something onyx trashed, from the operation log.
#[derive(Debug, Clone)]
pub struct Logged {
    pub path: PathBuf,
    pub time: jiff::Timestamp,
    pub bytes: u64,
}

/// RS-01: an item in a trash that onyx put there.
#[derive(Debug, Clone)]
pub struct Trashed {
    /// Where it was, and goes back to.
    pub path: PathBuf,
    pub time: jiff::Timestamp,
    pub bytes: u64,
    bin: PathBuf,
    name: String,
    identity: Identity,
}

impl Trashed {
    /// Where the item is now, which no other item shares.
    pub fn location(&self) -> PathBuf {
        self.bin.join("files").join(&self.name)
    }
}

/// RS-04: why an item stays in the trash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotRestored {
    Taken,
    NoFolder,
    Changed,
    LogFailed,
    Failed(Errno),
}

impl std::fmt::Display for NotRestored {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Taken => f.write_str("something is there now"),
            Self::NoFolder => f.write_str("its folder is gone"),
            Self::Changed => f.write_str("changed in the trash"),
            Self::LogFailed => f.write_str("the operation log can't be written"),
            Self::Failed(errno) => write!(f, "{errno}"),
        }
    }
}

/// RS-01: which of `logged` are still in a trash. Reads only.
pub fn trashed(logged: &[Logged], data_home: &Path, uid: Uid) -> Vec<Trashed> {
    let bins = Bins::new(data_home, uid);
    let home_dev = nearest_dev(&bins.home);
    let mut roots = vec![bins.home.clone()];
    for entry in logged {
        // The folder may be gone; its nearest ancestor is on the same filesystem.
        let Some(folder) = entry.path.ancestors().skip(1).find(|dir| dir.is_dir()) else {
            continue;
        };
        let Some(dev) = nearest_dev(folder).filter(|dev| Some(*dev) != home_dev) else {
            continue;
        };
        let root = topdir(folder, dev).join(format!(".Trash-{}", uid.as_raw()));
        if !roots.contains(&root) {
            roots.push(root);
        }
    }
    let mut found: Vec<Trashed> = roots
        .iter()
        .flat_map(|root| read_bin(root, uid, logged).unwrap_or_default())
        .collect();
    found.sort_by_key(|item| std::cmp::Reverse(item.time));
    found
}

fn read_bin(root: &Path, uid: Uid, logged: &[Logged]) -> Result<Vec<Trashed>, Errno> {
    let Some(bin) = Bin::open(root, uid, Execution::DryRun)? else {
        return Ok(Vec::new());
    };
    let listed = openat(&bin.info, ".", LIST, FileMode::empty())?;
    Ok(entry_names(&listed)?
        .iter()
        .filter_map(|info| {
            let name = info.to_str().ok()?.strip_suffix(".trashinfo")?;
            let (path, deleted) = read_info(&bin.info, info)?;
            // The same path may have been trashed more than once.
            let entry = logged
                .iter()
                .filter(|entry| entry.path == path)
                .min_by_key(|entry| {
                    deleted.map_or(0, |at| (entry.time.as_second() - at.as_second()).abs())
                })?;
            let stat = statat(&bin.files, name, AtFlags::SYMLINK_NOFOLLOW).ok()?;
            Some(Trashed {
                path,
                time: deleted.unwrap_or(entry.time),
                bytes: entry.bytes,
                bin: root.to_owned(),
                name: name.to_owned(),
                identity: Identity::from(&stat),
            })
        })
        .collect())
}

/// The path and date in a `.trashinfo`.
fn read_info(dir: &OwnedFd, name: &CStr) -> Option<(PathBuf, Option<jiff::Timestamp>)> {
    /// Longer than any path, so a stray huge file isn't read whole.
    const LIMIT: u64 = 64 * 1024;
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let file = File::from(openat(dir, name, flags, FileMode::empty()).ok()?);
    let mut text = String::new();
    file.take(LIMIT).read_to_string(&mut text).ok()?;
    let value = |key: &str| text.lines().find_map(|line| line.strip_prefix(key));
    let path = PathBuf::from(percent_decode(value("Path=")?)?);
    let deleted = value("DeletionDate=")
        .and_then(|date| jiff::civil::DateTime::strptime("%Y-%m-%dT%H:%M:%S", date).ok())
        .and_then(|date| date.to_zoned(jiff::tz::TimeZone::system()).ok())
        .map(|date| date.timestamp());
    is_valid(&path).then_some((path, deleted))
}

fn percent_decode(text: &str) -> Option<String> {
    let mut out = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let digit = |byte: Option<u8>| char::from(byte?).to_digit(16);
            let (high, low) = (digit(bytes.next())?, digit(bytes.next())?);
            out.push(u8::try_from(high * 16 + low).ok()?);
        } else {
            out.push(byte);
        }
    }
    String::from_utf8(out).ok()
}

/// RS-04 to RS-06: puts each item back where it was, or says why it stays. A dry run
/// makes the same checks and changes nothing.
pub fn restore(
    items: &[Trashed],
    ctx: &Context,
    execution: Execution,
) -> Result<Vec<Result<(), NotRestored>>, PlanRefused> {
    if ctx.euid.is_root() {
        return Err(PlanRefused::Root);
    }
    let mut log = match (&ctx.oplog, execution) {
        (Some(path), Execution::Live) => Some(
            OpLog::open(path)
                .map_err(|e| PlanRefused::OpLog(Errno::from_io_error(&e).unwrap_or(Errno::IO)))?,
        ),
        _ => None,
    };
    let mut log_failed = false;
    let mut results = Vec::with_capacity(items.len());
    for item in items {
        if log_failed {
            results.push(Err(NotRestored::LogFailed));
            continue;
        }
        let result = put_back(item, ctx.euid, execution);
        if let (Ok(()), Some(log)) = (&result, &mut log) {
            log_failed = log.record_restored(&item.path, item.bytes).is_err();
        }
        results.push(result);
    }
    Ok(results)
}

fn put_back(item: &Trashed, uid: Uid, execution: Execution) -> Result<(), NotRestored> {
    let bin = Bin::open(&item.bin, uid, Execution::DryRun)
        .map_err(NotRestored::Failed)?
        .ok_or(NotRestored::Changed)?;
    let now = statat(&bin.files, &item.name, AtFlags::SYMLINK_NOFOLLOW)
        .map_err(|_| NotRestored::Changed)?;
    if Identity::from(&now) != item.identity {
        return Err(NotRestored::Changed);
    }
    let (Some(folder), Some(name)) = (item.path.parent(), item.path.file_name()) else {
        return Err(NotRestored::NoFolder);
    };
    let folder = open_dir_nofollow(folder).map_err(|errno| match errno {
        Errno::NOENT | Errno::NOTDIR | Errno::LOOP => NotRestored::NoFolder,
        errno => NotRestored::Failed(errno),
    })?;
    match statat(&folder, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(_) => return Err(NotRestored::Taken),
        Err(Errno::NOENT) => {}
        Err(errno) => return Err(NotRestored::Failed(errno)),
    }
    if execution == Execution::DryRun {
        return Ok(());
    }
    #[cfg(test)]
    super::tests::assert_in_temp(&item.path);
    renameat_with(
        &bin.files,
        &item.name,
        &folder,
        name,
        RenameFlags::NOREPLACE,
    )
    .map_err(|errno| match errno {
        Errno::EXIST => NotRestored::Taken,
        errno => NotRestored::Failed(errno),
    })?;
    // Best effort: a stray .trashinfo without its item is harmless.
    let info = format!("{}.trashinfo", item.name);
    let _ = unlinkat(&bin.info, &info, AtFlags::empty());
    Ok(())
}
