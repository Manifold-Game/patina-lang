use super::*;

#[test]
fn a_write_that_fails_leaves_no_temporary_file_and_the_target_as_it_was() {
    let dir = std::env::temp_dir().join(format!("patina-write-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("a.component.wasm");
    write_atomic(&file, b"one").unwrap();
    write_atomic(&file, b"two").unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), b"two");
    // A folder stands where the file should go: the rename fails.
    let taken = dir.join("b.component.wasm");
    std::fs::create_dir_all(taken.join("inside")).unwrap();
    let e = write_atomic(&taken, b"three").unwrap_err();
    assert!(e.contains("b.component.wasm"), "{e}");
    let left: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(left.iter().all(|n| !n.ends_with(".patina-tmp")), "{left:?}");
    assert!(taken.join("inside").is_dir());
    // The temporary file is this process's own, and still ends as mods ignore it.
    let tmp = temp_path(&file);
    let name = tmp.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(
        name,
        format!("a.component.wasm.{}.patina-tmp", std::process::id())
    );
    std::fs::remove_dir_all(&dir).unwrap();
}
