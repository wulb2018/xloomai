//! 141: only operate below an exclusively created directory. The driver removes its parent.
#![forbid(unsafe_code)]
use std::fs::{self, File, FileType, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};

#[cfg(unix)]
use std::os::unix::fs::{symlink as link_file, FileExt, PermissionsExt};
#[cfg(windows)]
use std::os::windows::fs::{symlink_file as link_file, FileExt};

type Result<T> = io::Result<T>;

// One fixed key and one JSON scalar / byte list per line. No error text, handles or paths.
macro_rules! value {
    ($key:expr, $value:expr) => {
        println!("{}\t{:?}", $key, $value)
    };
}

fn outcome<T>(key: &str, result: Result<T>) -> Option<T> {
    match result {
        Ok(v) => {
            value!(key, "ok");
            Some(v)
        }
        Err(e) => {
            value!(key, format!("{:?}", e.kind()));
            if let Some(code) = e.raw_os_error() {
                value!(format!("{key}_os_code"), code);
            }
            None
        }
    }
}

fn positions(mut f: File) -> Result<()> {
    f.seek(SeekFrom::Start(1))?;
    let mut clone = f.try_clone()?;
    let mut independent = File::open("data")?;
    value!(
        "before",
        [
            f.stream_position()?,
            clone.stream_position()?,
            independent.stream_position()?
        ]
    );
    let mut buf = [0; 2];
    #[cfg(unix)]
    let n = f.read_at(&mut buf, 3)?;
    #[cfg(windows)]
    let n = f.seek_read(&mut buf, 3)?;
    value!("positional_count", n);
    value!("positional_bytes", &buf[..n]);
    value!(
        "after",
        [
            f.stream_position()?,
            clone.stream_position()?,
            independent.stream_position()?
        ]
    );
    f.seek(SeekFrom::Start(1))?;
    let count = clone.read(&mut buf)?;
    value!("clone_read", &buf[..count]);
    value!(
        "after_clone",
        [
            f.stream_position()?,
            clone.stream_position()?,
            independent.stream_position()?
        ]
    );
    let count = independent.read(&mut buf)?;
    value!("independent_read", &buf[..count]);
    value!(
        "after_independent",
        [
            f.stream_position()?,
            clone.stream_position()?,
            independent.stream_position()?
        ]
    );
    Ok(())
}

fn file_ops() -> Result<()> {
    value!("section", "file");
    outcome("open_missing", File::open("data"));
    let mut f = File::create_new("data")?;
    value!("created_length", f.metadata()?.len());
    value!("initial_write", f.write(b"abcdef")?);
    value!("initial_content", fs::read("data")?);
    outcome("exclusive_again", File::create_new("data"));
    let reopened = OpenOptions::new().write(true).create(true).open("data")?;
    value!("reopen_length", reopened.metadata()?.len());
    value!("reopen_content", fs::read("data")?);
    drop(reopened);
    positions(f)?;
    let mut append = OpenOptions::new().append(true).open("data")?;
    value!("append_seek", append.seek(SeekFrom::Start(0))?);
    value!("append_write", append.write(b"!")?);
    value!("append_position", append.stream_position()?);
    value!("append_content", fs::read("data")?);
    drop(append);
    let mut f = OpenOptions::new()
        .read(true)
        .write(true)
        .truncate(true)
        .open("data")?;
    value!("truncate_content", fs::read("data")?);
    value!("write_after_truncate", f.write(b"AB")?);
    f.rewind()?;
    value!("empty_read", f.read(&mut [])?);
    value!("empty_write", f.write(&[])?);
    value!("after_empty", f.stream_position()?);
    value!("content_after_empty", fs::read("data")?);
    value!("past_seek", f.seek(SeekFrom::Start(5))?);
    value!("length_after_seek", f.metadata()?.len());
    value!("past_read", f.read(&mut [0; 1])?);
    value!("past_position", f.stream_position()?);
    value!("past_write", f.write(b"Z")?);
    value!("final_content", fs::read("data")?);
    Ok(())
}

fn kind(t: FileType) -> &'static str {
    if t.is_symlink() {
        "symlink"
    } else if t.is_dir() {
        "directory"
    } else if t.is_file() {
        "file"
    } else {
        "other"
    }
}

fn entry(name: &str) -> Result<fs::DirEntry> {
    for item in fs::read_dir(".")? {
        let e = item?;
        if e.file_name() == name {
            return Ok(e);
        }
    }
    Err(io::ErrorKind::NotFound.into())
}

fn describe(name: &str) -> Result<()> {
    let e = entry(name)?;
    value!(format!("{name}_entry_type"), kind(e.file_type()?));
    value!(
        format!("{name}_entry_metadata"),
        kind(e.metadata()?.file_type())
    );
    value!(
        format!("{name}_nofollow"),
        kind(fs::symlink_metadata(name)?.file_type())
    );
    if let Some(metadata) = outcome(&format!("{name}_stat"), fs::metadata(name)) {
        value!(format!("{name}_follow"), kind(metadata.file_type()));
    }
    Ok(())
}

fn directory_ops() -> Result<()> {
    value!("section", "directory");
    fs::create_dir("folder")?;
    outcome("create_dir_again", fs::create_dir("folder"));
    fs::write("item", b"abc")?;
    let hard = outcome("hard_link", fs::hard_link("item", "hard")).is_some();
    let sym = outcome("symbolic_link", link_file("item", "sym")).is_some();
    describe("folder")?;
    describe("item")?;
    if hard {
        describe("hard")?;
    }
    if sym {
        describe("sym")?;
        value!(
            "relative_target",
            fs::read_link("sym")? == std::path::Path::new("item")
        );
    }
    let old_entry = entry("item")?;
    let old_metadata = old_entry.metadata()?;
    value!("before_length", old_metadata.len());
    value!("before_read", fs::read("item")?);
    OpenOptions::new()
        .append(true)
        .open("item")?
        .write_all(b"de")?;
    value!("saved_metadata_length", old_metadata.len());
    value!("held_entry_length", old_entry.metadata()?.len());
    value!("fresh_entry_length", entry("item")?.metadata()?.len());
    value!("path_metadata_length", fs::metadata("item")?.len());
    value!("after_read", fs::read("item")?);
    if hard {
        value!("hard_read", fs::read("hard")?);
    }
    if sym {
        value!("symbolic_read", fs::read("sym")?);
    }
    fs::rename("item", "moved")?;
    outcome("old_path_after_rename", fs::metadata("item"));
    value!("moved_read", fs::read("moved")?);
    if hard {
        value!("hard_after_rename", fs::read("hard")?);
    }
    if sym {
        value!(
            "dangling_nofollow",
            kind(fs::symlink_metadata("sym")?.file_type())
        );
        outcome("dangling_follow", fs::metadata("sym"));
    }
    Ok(())
}

fn permissions() -> Result<()> {
    value!("section", "permissions");
    fs::write("access", b"R")?;
    let original = fs::metadata("access")?.permissions();
    value!("initial_readonly", original.readonly());
    #[cfg(unix)]
    let restricted = {
        value!(
            "initial_unix_mode",
            format!("{:04o}", original.mode() & 0o7777)
        );
        fs::Permissions::from_mode(0o400)
    };
    #[cfg(windows)]
    let restricted = {
        let mut p = original.clone();
        p.set_readonly(true);
        p
    };
    if outcome("restrict", fs::set_permissions("access", restricted)).is_some() {
        let current = fs::metadata("access")?.permissions();
        value!("restricted_readonly", current.readonly());
        #[cfg(unix)]
        value!(
            "restricted_unix_mode",
            format!("{:04o}", current.mode() & 0o7777)
        );
        outcome("read_open", File::open("access"));
        outcome("write_open", OpenOptions::new().write(true).open("access"));
        fs::set_permissions("access", original)?;
        value!(
            "restored_readonly",
            fs::metadata("access")?.permissions().readonly()
        );
        outcome(
            "restored_write_open",
            OpenOptions::new().write(true).open("access"),
        );
    }
    Ok(())
}

fn main() -> Result<()> {
    fs::create_dir("fixture")?;
    std::env::set_current_dir("fixture")?;
    file_ops()?;
    directory_ops()?;
    permissions()
}
