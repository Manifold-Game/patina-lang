//! Which host a command runs on: `--host`, the only one, or the one that claims the
//! project's folder by its manifest.

use std::path::{Path, PathBuf};

use patina_cli::{HostFactory, choose, take_host};

/// A host that claims a folder holding its manifest.
struct Fake(&'static str, &'static str);

impl HostFactory for Fake {
    fn id(&self) -> &str {
        self.0
    }
    fn claims(&self, dir: &Path) -> bool {
        dir.join(self.1).is_file()
    }
    fn usage(&self) -> String {
        String::new()
    }
    fn run(&self, _: &str, _: &[String]) -> Result<i32, String> {
        Ok(0)
    }
}

const A: Fake = Fake("a", "a.toml");
const B: Fake = Fake("b", "b.toml");

/// A fresh folder holding `manifest`.
fn project(manifest: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("patina-cli-{manifest}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(manifest), "").unwrap();
    dir
}

fn args(xs: &[&str]) -> Vec<String> {
    xs.iter().map(|x| x.to_string()).collect()
}

#[test]
fn a_project_is_the_host_s_that_claims_its_folder() {
    let hosts: [&dyn HostFactory; 2] = [&A, &B];
    let dir = project("b.toml");
    let a = args(&["--flag", "x", dir.to_str().unwrap()]);
    assert_eq!(choose(&hosts, None, &a).unwrap().id(), "b");
    let none = args(&["nowhere"]);
    let e = choose(&hosts, None, &none).err().unwrap();
    assert!(e.contains("no host claims this project"), "{e}");
}

#[test]
fn host_names_one_and_the_only_one_needs_no_naming() {
    let hosts: [&dyn HostFactory; 2] = [&A, &B];
    let mut a = args(&["check", "--host", "a", "dir"]);
    let named = take_host(&mut a).unwrap();
    assert_eq!(a, args(&["check", "dir"]));
    assert_eq!(choose(&hosts, named.as_deref(), &a).unwrap().id(), "a");
    let e = choose(&hosts, Some("c"), &a).err().unwrap();
    assert!(e.contains("no host `c` (it has: a, b)"), "{e}");
    assert_eq!(choose(&[&B], None, &args(&["x"])).unwrap().id(), "b");
    assert!(take_host(&mut args(&["--host"])).is_err());
}

/// A host that owns a manifest, as Manifold owns `mod.toml`.
struct Owning;

impl HostFactory for Owning {
    fn id(&self) -> &str {
        "owning"
    }
    fn claims(&self, dir: &Path) -> bool {
        dir.join("owned.toml").is_file()
    }
    fn usage(&self) -> String {
        "build <dir>\n\nlsp\n".into()
    }
    fn version(&self) -> String {
        "owning 1.2\nSDK 3\n".into()
    }
    fn manifests(&self) -> &[&str] {
        &["owned.toml"]
    }
    fn run(&self, _: &str, _: &[String]) -> Result<i32, String> {
        Ok(0)
    }
}

#[test]
fn a_host_describes_itself_for_the_front_end() {
    let d: serde_json::Value = serde_json::from_str(&patina_cli::describe(&Owning)).unwrap();
    assert_eq!(
        d,
        serde_json::json!({
            "patina-host": patina_cli::HOST_PROTOCOL,
            "id": "owning",
            "version": "owning 1.2\nSDK 3",
            "manifests": ["owned.toml"],
            "usage": ["build <dir>", "lsp"],
        })
    );
    // A host that owns nothing says so.
    let d: serde_json::Value = serde_json::from_str(&patina_cli::describe(&A)).unwrap();
    assert_eq!(d["manifests"], serde_json::json!([]));
    assert_eq!(d["version"], "host a");
}
