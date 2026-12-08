use agentmail_worker::runtime::TemporaryDirectory;
use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::PathBuf;
use std::process::{Command, Output};

const BINARIES: [&str; 2] = ["agentmail-hook", "agentmail-ssh"];

struct Fixture {
    home: TemporaryDirectory,
}

impl Fixture {
    fn new() -> Self {
        let fixture = Self {
            home: TemporaryDirectory::new(&std::env::temp_dir(), "agentmail-claude-hooks-test.")
                .unwrap(),
        };
        fs::create_dir_all(fixture.binary(BINARIES[0]).parent().unwrap()).unwrap();
        for name in BINARIES {
            let path = fixture.binary(name);
            fs::write(&path, b"").unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
        }
        fixture
    }

    fn binary(&self, name: &str) -> PathBuf {
        self.home.path().join(".local/lib/agentmail").join(name)
    }

    fn settings(&self) -> PathBuf {
        self.home.path().join(".claude/settings.json")
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_agentmail-install-claude-hooks"))
            .env("HOME", self.home.path())
            .args(args)
            .output()
            .unwrap()
    }
}

#[test]
fn missing_client_binary_points_to_macos_client_install() {
    for name in BINARIES {
        let fixture = Fixture::new();
        let binary = fixture.binary(name);
        fs::remove_file(&binary).unwrap();

        let output = fixture.run(&["--apply"]);
        assert!(!output.status.success(), "{output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("install the macOS Agentmail client first")
                && stderr.contains(&binary.display().to_string()),
            "{stderr}"
        );
        assert!(!fixture.settings().exists());
    }
}

#[test]
fn other_metadata_errors_do_not_point_to_macos_client_install() {
    let fixture = Fixture::new();
    let binary = fixture.binary(BINARIES[0]);
    fs::remove_file(&binary).unwrap();
    symlink(BINARIES[0], &binary).unwrap();
    let expected = fs::metadata(binary).unwrap_err();

    let output = fixture.run(&["--apply"]);
    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(&format!("{expected:?}")), "{stderr}");
    assert!(
        !stderr.contains("install the macOS Agentmail client first"),
        "{stderr}"
    );
    assert!(!fixture.settings().exists());
}
