//! Keeps the log directory from growing without bound: old session directories and old frame
//! dumps are removed at game start, and nothing is written when the disk is nearly full.
//!
//! Only directories named by a process id are touched, never the current one, and never one that
//! holds a `.keep` file. A `.no-prune` file in the log directory turns removal off; the planned
//! removals are then listed in `prune-plan.txt`.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub const KEEP_DIRECTORIES: usize = 10;
pub const LOG_BYTES_LIMIT: u64 = 50 << 20;
pub const DUMP_BYTES_LIMIT: u64 = 1 << 30;
pub const FREE_FLOOR: u64 = 5 << 30;
const DISABLE_FILE: &str = ".no-prune";
const KEEP_FILE: &str = ".keep";
const PLAN_FILE: &str = "prune-plan.txt";

#[derive(Clone, Copy)]
pub struct Limits {
    pub keep_directories: usize,
    pub log_bytes: u64,
    pub dump_bytes: u64,
}

pub const LIMITS: Limits = Limits {
    keep_directories: KEEP_DIRECTORIES,
    log_bytes: LOG_BYTES_LIMIT,
    dump_bytes: DUMP_BYTES_LIMIT,
};

struct Session {
    path: PathBuf,
    modified: SystemTime,
    log_bytes: u64,
    dumps: Vec<(PathBuf, u64)>,
    protected: bool,
}

impl Session {
    fn dump_bytes(&self) -> u64 {
        self.dumps.iter().map(|(_, bytes)| bytes).sum()
    }
}

#[derive(Debug, PartialEq)]
pub enum Removal {
    Directory(PathBuf, u64),
    Dump(PathBuf, u64),
}

impl Removal {
    pub fn bytes(&self) -> u64 {
        match self {
            Removal::Directory(_, bytes) | Removal::Dump(_, bytes) => *bytes,
        }
    }

    fn line(&self) -> String {
        match self {
            Removal::Directory(path, bytes) => format!("directory {} {bytes}", path.display()),
            Removal::Dump(path, bytes) => format!("dump {} {bytes}", path.display()),
        }
    }
}

fn scan(base: &Path, current: &Path) -> Vec<Session> {
    let Ok(entries) = fs::read_dir(base) else {
        return Vec::new();
    };
    let mut sessions = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let named_by_process = entry
            .file_name()
            .to_str()
            .is_some_and(|name| !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_digit()));
        let is_real_directory = entry.file_type().is_ok_and(|kind| kind.is_dir());
        if !named_by_process || !is_real_directory {
            continue;
        }
        let mut session = Session {
            protected: path == current,
            modified: SystemTime::UNIX_EPOCH,
            log_bytes: 0,
            dumps: Vec::new(),
            path: path.clone(),
        };
        let mut newest: Option<SystemTime> = None;
        if let Ok(files) = fs::read_dir(&path) {
            for file in files.flatten() {
                let Ok(metadata) = file.metadata() else { continue };
                if !metadata.is_file() {
                    continue;
                }
                let name = file.file_name();
                let name = name.to_string_lossy();
                if name == KEEP_FILE {
                    session.protected = true;
                }
                if let Ok(modified) = metadata.modified() {
                    newest = Some(newest.map_or(modified, |newest| newest.max(modified)));
                }
                if name.starts_with("dump-") && name.ends_with(".raw") {
                    session.dumps.push((file.path(), metadata.len()));
                } else {
                    session.log_bytes += metadata.len();
                }
            }
        }
        session.dumps.sort();
        session.modified = newest
            .or_else(|| fs::metadata(&path).and_then(|metadata| metadata.modified()).ok())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        sessions.push(session);
    }
    sessions
}

fn plan_removals(mut sessions: Vec<Session>, limits: Limits) -> Vec<Removal> {
    sessions.sort_by_key(|session| std::cmp::Reverse(session.modified));
    let mut removals = Vec::new();
    let mut kept = Vec::new();
    for (rank, session) in sessions.into_iter().enumerate() {
        if rank >= limits.keep_directories && !session.protected {
            removals.push(Removal::Directory(
                session.path.clone(),
                session.log_bytes + session.dump_bytes(),
            ));
        } else {
            kept.push(session);
        }
    }
    let mut log_total: u64 = kept.iter().map(|session| session.log_bytes).sum();
    for index in (0..kept.len()).rev() {
        if log_total <= limits.log_bytes {
            break;
        }
        if !kept[index].protected {
            let session = kept.remove(index);
            log_total -= session.log_bytes;
            removals.push(Removal::Directory(
                session.path.clone(),
                session.log_bytes + session.dump_bytes(),
            ));
        }
    }
    let mut dump_total: u64 = kept.iter().map(Session::dump_bytes).sum();
    for session in kept.iter().rev().filter(|session| !session.protected) {
        for (path, bytes) in &session.dumps {
            if dump_total <= limits.dump_bytes {
                return removals;
            }
            dump_total -= bytes;
            removals.push(Removal::Dump(path.clone(), *bytes));
        }
    }
    removals
}

pub fn plan(base: &Path, current: &Path, limits: Limits) -> Vec<Removal> {
    plan_removals(scan(base, current), limits)
}

fn apply(removals: &[Removal]) {
    for removal in removals {
        let _ = match removal {
            Removal::Directory(path, _) => fs::remove_dir_all(path),
            Removal::Dump(path, _) => fs::remove_file(path),
        };
    }
}

/// Plans the removals and applies them when approved. Returns a line for `layer.log`, or `None`
/// when there is nothing to remove.
pub fn run(base: &Path, current: &Path, limits: Limits) -> Option<String> {
    let removals = plan(base, current, limits);
    let plan_path = base.join(PLAN_FILE);
    if removals.is_empty() {
        let _ = fs::remove_file(plan_path);
        return None;
    }
    let megabytes = removals.iter().map(Removal::bytes).sum::<u64>() as f64 / 1_048_576.0;
    if !base.join(DISABLE_FILE).exists() {
        apply(&removals);
        let _ = fs::remove_file(plan_path);
        return Some(format!(
            "retention: removed {} items, {megabytes:.0} MB\n",
            removals.len()
        ));
    }
    let listing: Vec<String> = removals.iter().map(Removal::line).collect();
    let _ = fs::write(plan_path, listing.join("\n") + "\n");
    Some(format!(
        "retention: {} items, {megabytes:.0} MB would be removed; listed in {PLAN_FILE}, pruning is off ({DISABLE_FILE} exists)\n",
        removals.len()
    ))
}

/// Prunes old session directories on a low-priority thread; `report` receives the one-line outcome.
pub fn start(base: String, current: String, report: impl FnOnce(String) + Send + 'static) {
    let _ = std::thread::Builder::new()
        .name("deckfg-retention".into())
        .spawn(move || {
            crate::recorder::lower_priority();
            if let Some(line) = run(Path::new(&base), Path::new(&current), LIMITS) {
                report(line);
            }
        });
}

/// Free bytes on the filesystem holding `path`, where the platform can tell.
#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
pub fn free_bytes(path: &Path) -> Option<u64> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    extern "C" {
        fn statvfs(path: *const std::ffi::c_char, buffer: *mut u64) -> i32;
    }
    let path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut buffer = [0u64; 16];
    // struct statvfs on 64-bit Linux: f_bsize, f_frsize, f_blocks, f_bfree, f_bavail, ... (112 bytes)
    // SAFETY: `path` is a NUL-terminated C string and `buffer` is 128 bytes, larger than struct statvfs.
    let status = unsafe { statvfs(path.as_ptr(), buffer.as_mut_ptr()) };
    (status == 0).then(|| buffer[1].saturating_mul(buffer[4]))
}

#[cfg(not(all(target_os = "linux", target_pointer_width = "64")))]
pub fn free_bytes(_path: &Path) -> Option<u64> {
    None
}

pub fn has_room(path: &Path) -> bool {
    free_bytes(path).is_none_or(|free| free >= FREE_FLOOR)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn directory(base: &Path, name: &str, age_minutes: u64, log: usize, dumps: &[usize]) -> PathBuf {
        let path = base.join(name);
        fs::create_dir_all(&path).unwrap();
        let modified = SystemTime::now() - Duration::from_secs(age_minutes * 60);
        let write = |file: &str, bytes: usize| {
            let target = path.join(file);
            fs::write(&target, vec![0u8; bytes]).unwrap();
            fs::OpenOptions::new()
                .write(true)
                .open(&target)
                .unwrap()
                .set_modified(modified)
                .unwrap();
        };
        write("layer.log", log);
        for (index, bytes) in dumps.iter().enumerate() {
            write(&format!("dump-{index:06}-swapchain.raw"), *bytes);
        }
        path
    }

    fn base(name: &str) -> PathBuf {
        let base = std::env::temp_dir().join(format!("deckfg-retention-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        base
    }

    const SMALL: Limits = Limits {
        keep_directories: 3,
        log_bytes: 1000,
        dump_bytes: 1000,
    };

    #[test]
    fn the_oldest_directories_beyond_the_count_go() {
        let base = base("count");
        for index in 0..6u64 {
            directory(&base, &format!("{}", 100 + index), index * 10, 10, &[]);
        }
        let current = base.join("100");
        let removals = plan(&base, &current, SMALL);
        let names: Vec<String> = removals
            .iter()
            .map(|removal| match removal {
                Removal::Directory(path, _) => path.file_name().unwrap().to_string_lossy().into_owned(),
                Removal::Dump(..) => unreachable!(),
            })
            .collect();
        assert_eq!(names.len(), 3);
        assert!(names.contains(&"105".to_string()) && names.contains(&"104".to_string()));
        assert!(!names.contains(&"100".to_string()));
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn current_and_kept_directories_are_never_removed() {
        let base = base("protected");
        for index in 0..6u64 {
            directory(&base, &format!("{}", 200 + index), index * 10, 10, &[500]);
        }
        fs::write(base.join("205").join(KEEP_FILE), b"").unwrap();
        let current = base.join("204");
        let removals = plan(
            &base,
            &current,
            Limits {
                keep_directories: 1,
                ..SMALL
            },
        );
        for removal in &removals {
            let path = match removal {
                Removal::Directory(path, _) | Removal::Dump(path, _) => path,
            };
            assert!(!path.starts_with(base.join("204")) && !path.starts_with(base.join("205")));
        }
        assert!(!removals.is_empty());
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn dumps_are_trimmed_oldest_first_down_to_their_limit() {
        let base = base("dumps");
        directory(&base, "300", 0, 10, &[400]);
        directory(&base, "301", 10, 10, &[400, 400]);
        directory(&base, "302", 20, 10, &[400, 400]);
        let current = base.join("300");
        let removals = plan(
            &base,
            &current,
            Limits {
                keep_directories: 10,
                ..SMALL
            },
        );
        let freed: u64 = removals.iter().map(Removal::bytes).sum();
        assert_eq!(freed, 1200);
        assert!(removals.iter().all(|removal| matches!(removal, Removal::Dump(path, _) if path.starts_with(base.join("302")) || path.starts_with(base.join("301")))));
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn only_directories_named_by_a_process_are_considered() {
        let base = base("names");
        directory(&base, "notes", 500, 10_000, &[]);
        directory(&base, "400", 0, 10, &[]);
        assert!(plan(
            &base,
            &base.join("400"),
            Limits {
                keep_directories: 0,
                ..SMALL
            }
        )
        .is_empty());
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn removal_is_on_unless_the_directory_says_otherwise() {
        let base = base("approval");
        for index in 0..5u64 {
            directory(&base, &format!("{}", 500 + index), index, 10, &[]);
        }
        let current = base.join("500");
        fs::write(base.join(DISABLE_FILE), b"").unwrap();
        let line = run(&base, &current, SMALL).unwrap();
        assert!(line.contains("pruning is off"));
        assert_eq!(fs::read_dir(&base).unwrap().count(), 7);
        let listing = fs::read_to_string(base.join(PLAN_FILE)).unwrap();
        assert_eq!(listing.lines().count(), 2);
        fs::remove_file(base.join(DISABLE_FILE)).unwrap();
        assert!(run(&base, &current, SMALL).unwrap().contains("removed 2 items"));
        assert!(base.join("500").exists() && !base.join("504").exists());
        assert!(!base.join(PLAN_FILE).exists());
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn free_space_is_known_on_linux() {
        if cfg!(all(target_os = "linux", target_pointer_width = "64")) {
            assert!(free_bytes(&std::env::temp_dir()).is_some());
        }
    }
}
