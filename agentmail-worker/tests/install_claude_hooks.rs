use agentmail_worker::runtime::TemporaryDirectory;
use serde_json::{json, Value};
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

    fn write_settings(&self, contents: &[u8]) {
        let path = self.settings();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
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
            stderr.contains("先に macOS 版 Agentmail クライアントをインストールしてください")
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
        !stderr.contains("先に macOS 版 Agentmail クライアントをインストールしてください"),
        "{stderr}"
    );
    assert!(!fixture.settings().exists());
}

fn installed_hook(stop: bool) -> Value {
    let flag = if stop { "--stop " } else { "" };
    let command = format!(
        r#""$HOME/.local/lib/agentmail/agentmail-hook" {flag}--claude-registered "$HOME/.local/lib/agentmail/agentmail-ssh" "$HOME/.local/share/agentmail/notification-state""#
    );
    json!({"hooks": [{"type": "command", "command": command, "timeout": 5}]})
}

#[test]
fn preview_leaves_home_unchanged_and_apply_creates_settings() {
    let fixture = Fixture::new();

    let preview = fixture.run(&[]);
    assert!(preview.status.success(), "{preview:?}");
    let stdout = String::from_utf8_lossy(&preview.stdout);
    assert!(stdout.contains("Would add PostToolUse, Stop"), "{stdout}");
    assert!(!fixture.settings().parent().unwrap().exists());

    let output = fixture.run(&["--apply"]);
    assert!(output.status.success(), "{output:?}");
    let path = fixture.settings();
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let settings: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert_eq!(
        settings,
        json!({"hooks": {"PostToolUse": [installed_hook(false)], "Stop": [installed_hook(true)]}})
    );
}

#[test]
fn apply_preserves_existing_settings_and_is_idempotent() {
    let fixture = Fixture::new();
    let custom =
        json!({"matcher": "Bash", "hooks": [{"type": "command", "command": "echo custom"}]});
    let mut settings = json!({"env": {"EXAMPLE": "on"}, "hooks": {"PostToolUse": [custom]}});
    fixture.write_settings(&serde_json::to_vec(&settings).unwrap());
    fs::set_permissions(fixture.settings(), fs::Permissions::from_mode(0o640)).unwrap();

    let output = fixture.run(&["--apply"]);
    assert!(output.status.success(), "{output:?}");
    let installed = fs::read(fixture.settings()).unwrap();
    settings["hooks"]["PostToolUse"] = json!([custom, installed_hook(false)]);
    settings["hooks"]["Stop"] = json!([installed_hook(true)]);
    assert_eq!(
        serde_json::from_slice::<Value>(&installed).unwrap(),
        settings
    );
    assert_eq!(
        fs::metadata(fixture.settings())
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o640
    );

    let repeat = fixture.run(&["--apply"]);
    assert!(repeat.status.success(), "{repeat:?}");
    let stdout = String::from_utf8_lossy(&repeat.stdout);
    assert!(
        stdout.contains("Agentmail hooks already configured"),
        "{stdout}"
    );
    assert_eq!(fs::read(fixture.settings()).unwrap(), installed);
}

#[test]
fn apply_rejects_duplicate_settings_keys_without_writing() {
    let fixture = Fixture::new();
    let original = br#"{"env":{"EXAMPLE":"one","EXAMPLE":"two"}}"#;
    fixture.write_settings(original);

    let output = fixture.run(&["--apply"]);
    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("duplicate key in Claude settings"),
        "{stderr}"
    );
    assert_eq!(fs::read(fixture.settings()).unwrap(), original);
}

#[test]
fn apply_rejects_a_settings_symlink_without_writing() {
    let fixture = Fixture::new();
    let target = fixture.home.path().join("settings-target.json");
    let original = b"{}\n";
    fs::write(&target, original).unwrap();
    let path = fixture.settings();
    fs::create_dir(path.parent().unwrap()).unwrap();
    symlink(&target, &path).unwrap();

    let output = fixture.run(&["--apply"]);
    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("expected an ordinary Claude settings file"),
        "{stderr}"
    );
    assert_eq!(fs::read_link(path).unwrap(), target);
    assert_eq!(fs::read(target).unwrap(), original);
}

fn assert_unusable_client_binary(fixture: &Fixture, binary: &std::path::Path) {
    let original = b"{ \"env\": {\"EXAMPLE\": \"on\"} }\n";
    fixture.write_settings(original);

    let output = fixture.run(&["--apply"]);
    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("先に macOS 版 Agentmail クライアントをインストールしてください")
            && stderr.contains(&binary.display().to_string()),
        "{stderr}"
    );
    assert_eq!(fs::read(fixture.settings()).unwrap(), original);
}

#[test]
fn apply_rejects_non_executable_client_binaries() {
    for name in BINARIES {
        let fixture = Fixture::new();
        let binary = fixture.binary(name);
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o600)).unwrap();

        assert_unusable_client_binary(&fixture, &binary);
    }
}

#[test]
fn apply_rejects_directories_in_place_of_client_binaries() {
    for name in BINARIES {
        let fixture = Fixture::new();
        let binary = fixture.binary(name);
        fs::remove_file(&binary).unwrap();
        fs::create_dir(&binary).unwrap();
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o700)).unwrap();

        assert_unusable_client_binary(&fixture, &binary);
    }
}

#[test]
fn apply_adds_unrestricted_hook_alongside_matching_command_with_a_matcher() {
    let fixture = Fixture::new();
    let mut restricted = installed_hook(false);
    restricted["matcher"] = json!("Bash");
    let original = json!({
        "hooks": {"PostToolUse": [restricted], "Stop": [installed_hook(true)]}
    });
    fixture.write_settings(&serde_json::to_vec(&original).unwrap());

    let output = fixture.run(&["--apply"]);
    assert!(output.status.success(), "{output:?}");
    let installed: Value = serde_json::from_slice(&fs::read(fixture.settings()).unwrap()).unwrap();
    assert_eq!(
        installed,
        json!({
            "hooks": {
                "PostToolUse": [restricted, installed_hook(false)],
                "Stop": [installed_hook(true)]
            }
        })
    );
}

#[test]
fn apply_preserves_hooks_with_explicit_unrestricted_matchers() {
    for matcher in ["", "*"] {
        let fixture = Fixture::new();
        let mut post_tool_use = installed_hook(false);
        post_tool_use["matcher"] = json!(matcher);
        let settings = json!({
            "hooks": {"PostToolUse": [post_tool_use], "Stop": [installed_hook(true)]}
        });
        let mut original = serde_json::to_vec_pretty(&settings).unwrap();
        original.push(b'\n');
        fixture.write_settings(&original);

        let output = fixture.run(&["--apply"]);
        assert!(output.status.success(), "matcher {matcher:?}: {output:?}");
        assert_eq!(
            fs::read(fixture.settings()).unwrap(),
            original,
            "matcher {matcher:?}"
        );
    }
}
