use super::*;
use crate::disk::MemDisk;
use std::io::Write;

/// A zip of `files`, as the engine's packer writes one.
pub fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut out);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in files {
            z.start_file(*name, opts).unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap();
    }
    out.into_inner()
}

fn disk_with(files: &[(&str, &[u8])]) -> (Rc<MemDisk>, ArchiveDisk) {
    let mem = Rc::new(MemDisk::new());
    mem.put("deps/pumps.mod", zip_of(files));
    mem.put("deps/plain/mod.toml", "[package]\nid = \"plain\"\n");
    let disk = ArchiveDisk::new(Rc::clone(&mem) as Rc<dyn Disk>);
    (mem, disk)
}

#[test]
fn a_package_reads_as_the_folder_it_was_packed_from() {
    let (_, disk) = disk_with(&[
        ("mod.toml", b"[package]\nid = \"pumps\"\n"),
        ("mod.wasm", b"\0asm"),
        ("data/items/pump.ron", b"Item()"),
        ("data/items/valve.ron", b"Item()"),
    ]);
    let p = Path::new("deps/pumps.mod");
    assert_eq!(
        disk.read(&p.join("mod.toml")).unwrap(),
        b"[package]\nid = \"pumps\"\n"
    );
    assert_eq!(disk.read(&p.join("mod.wasm")).unwrap(), b"\0asm");
    let mut root = disk.list(p);
    root.sort();
    assert_eq!(
        root,
        [
            ("data".to_string(), true),
            ("mod.toml".to_string(), false),
            ("mod.wasm".to_string(), false)
        ]
    );
    let mut items = disk.list(&p.join("data/items"));
    items.sort();
    assert_eq!(
        items,
        [
            ("pump.ron".to_string(), false),
            ("valve.ron".to_string(), false)
        ]
    );
    assert!(disk.stamp(&p.join("data/items/pump.ron")).is_some());
    assert!(disk.stamp(&p.join("scripts/x.pta")).is_none());
    assert_eq!(
        disk.read(&p.join("nothing")).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
    // Everything else is the wrapped disk's.
    assert_eq!(
        disk.read(Path::new("deps/plain/mod.toml")).unwrap(),
        b"[package]\nid = \"plain\"\n"
    );
}

#[test]
fn a_package_replaced_is_read_again_and_its_entries_change() {
    let (mem, disk) = disk_with(&[("mod.toml", b"[package]\nid = \"pumps\"\n")]);
    let p = Path::new("deps/pumps.mod/mod.toml");
    let before = disk.stamp(p).unwrap();
    mem.put(
        "deps/pumps.mod",
        zip_of(&[(
            "mod.toml",
            b"[package]\nid = \"pumps\"\nversion = \"0.2.0\"\n",
        )]),
    );
    let after = disk.stamp(p).unwrap();
    assert_ne!(before, after);
    assert!(
        String::from_utf8(disk.read(p).unwrap())
            .unwrap()
            .contains("0.2.0")
    );
}

#[test]
fn a_package_is_never_written() {
    let (_, disk) = disk_with(&[("mod.toml", b"x")]);
    let e = disk
        .write(Path::new("deps/pumps.mod/mod.toml"), b"y")
        .unwrap_err();
    assert!(e.contains("never written"), "{e}");
    assert!(disk.delete(Path::new("deps/pumps.mod/mod.toml")).is_err());
    // Beside it, writing is the wrapped disk's.
    disk.write(Path::new("deps/plain/out.txt"), b"z").unwrap();
}

#[test]
fn a_package_that_is_no_zip_or_leaves_itself_is_refused() {
    let mem = Rc::new(MemDisk::new());
    mem.put("bad.mod", b"not a zip");
    mem.put("escape.mod", zip_of(&[("../outside.txt", b"x")]));
    let disk = ArchiveDisk::new(Rc::clone(&mem) as Rc<dyn Disk>);
    assert!(
        disk.problem(Path::new("bad.mod"))
            .unwrap()
            .contains("not a package")
    );
    assert!(
        disk.problem(Path::new("escape.mod"))
            .unwrap()
            .contains("leaves the package")
    );
    assert!(disk.read(Path::new("bad.mod/mod.toml")).is_err());
    assert!(disk.list(Path::new("bad.mod")).is_empty());
}

#[test]
fn names_that_leave_a_package_are_caught() {
    for bad in ["", "/abs", "a/../b", "..", "a\\b", "c:/x", "a//b", "./a"] {
        assert!(!safe(bad), "{bad:?}");
    }
    for good in [
        "mod.toml",
        "data/items/pump.ron",
        "bundle/interfaces/x.d.ts",
    ] {
        assert!(safe(good), "{good:?}");
    }
}
