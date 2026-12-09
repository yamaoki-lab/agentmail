use agentmail_worker::runtime::TemporaryDirectory;
use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const HOOK_INSTALLER: &str = "agentmail-install-claude-hooks";
const CUSTOM_COMMAND: &[u8] = b"#!/bin/sh\necho custom command\n";

struct Fixture {
    directory: TemporaryDirectory,
}

impl Fixture {
    fn new() -> Self {
        let fixture = Self {
            directory: TemporaryDirectory::new(&std::env::temp_dir(), "agentmail-install-test.")
                .unwrap(),
        };
        fs::create_dir_all(fixture.home().join(".local/bin")).unwrap();
        fs::create_dir(fixture.home().join("binaries")).unwrap();
        fixture.write_binary("agentmail-ssh", "#!/bin/sh\nexit 0\n");
        fixture.write_binary("agentmail-hook", "#!/bin/sh\nexit 0\n");
        fixture.write_binary(HOOK_INSTALLER, "#!/bin/sh\nexit 0\n");
        let key = fixture.home().join("key");
        let known_hosts = fixture.home().join("known-hosts");
        fs::write(&key, "").unwrap();
        fs::write(&known_hosts, "").unwrap();
        let mut config = String::new();
        for prefix in ["MAC", "CODEX"] {
            config.push_str(&format!(
                "{prefix}_SSH_HOST=mail.example.test\n{prefix}_SSH_PORT=2222\n{prefix}_IPV4=no\n\
                 {prefix}_SSH_KEY={}\n{prefix}_KNOWN_HOSTS={}\n",
                key.display(),
                known_hosts.display(),
            ));
        }
        fs::write(fixture.home().join("agentmail.conf"), config).unwrap();
        fixture
    }

    fn home(&self) -> &Path {
        self.directory.path()
    }

    fn command_path(&self, name: &str) -> PathBuf {
        self.home().join(".local/bin").join(name)
    }

    fn write_binary(&self, name: &str, contents: &str) {
        let path = self.home().join("binaries").join(name);
        fs::write(&path, contents).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    }

    fn install_command(&self, platform: &str) -> Command {
        let mut command = Command::new("sh");
        command
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .args(["install-client.sh", platform])
            .arg(self.home().join("agentmail.conf"))
            .arg(self.home().join("binaries"))
            .env("HOME", self.home());
        command
    }

    fn install(&self, platform: &str) -> Output {
        self.install_command(platform).output().unwrap()
    }

    fn assert_mac_install_refused(&self) {
        let output = self.install("mac");
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(self.command_path(HOOK_INSTALLER).to_str().unwrap()));
        assert!(!self.command_path("agentmail").exists());
        assert!(!self.home().join(".local/lib/agentmail").exists());
    }
}

#[test]
fn mac_install_preserves_an_unmanaged_hook_installer() {
    let fixture = Fixture::new();
    let path = fixture.command_path(HOOK_INSTALLER);
    fs::write(&path, CUSTOM_COMMAND).unwrap();

    fixture.assert_mac_install_refused();

    assert_eq!(fs::read(path).unwrap(), CUSTOM_COMMAND);
}

#[test]
fn mac_install_preserves_hook_installer_symlinks() {
    for target_exists in [false, true] {
        let fixture = Fixture::new();
        let target = fixture.home().join("custom");
        if target_exists {
            fs::write(
                &target,
                b"#!/bin/sh\n# Installed by agentmail install-client.sh\n",
            )
            .unwrap();
        }
        let path = fixture.command_path(HOOK_INSTALLER);
        symlink(&target, &path).unwrap();

        fixture.assert_mac_install_refused();

        assert_eq!(fs::read_link(path).unwrap(), target);
        assert_eq!(target.exists(), target_exists);
    }
}

#[test]
fn mac_install_updates_a_managed_hook_installer() {
    let fixture = Fixture::new();
    let output = fixture.install("mac");
    assert!(output.status.success(), "{output:?}");
    fixture.write_binary(
        HOOK_INSTALLER,
        "#!/bin/sh\nprintf '%s\\n' 'updated hook installer' \"$@\"\n",
    );

    let output = fixture.install("mac");
    assert!(output.status.success(), "{output:?}");

    let output = Command::new(fixture.command_path(HOOK_INSTALLER))
        .env("HOME", fixture.home())
        .arg("argument with spaces")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        output.stdout,
        b"updated hook installer\nargument with spaces\n"
    );
}

#[test]
fn mac_install_removes_staged_files_after_hook_launcher_failure() {
    let fixture = Fixture::new();
    let shims = fixture.home().join("shims");
    fs::create_dir(&shims).unwrap();
    let chmod = shims.join("chmod");
    fs::write(
        &chmod,
        r#"#!/bin/sh
case "$2" in
    */.agentmail-install-claude-hooks.*)
        test -f "$2" || exit 1
        echo 'Injected hook launcher chmod failure' >&2
        exit 42
        ;;
esac
PATH="${PATH#*:}" exec chmod "$@"
"#,
    )
    .unwrap();
    fs::set_permissions(chmod, fs::Permissions::from_mode(0o700)).unwrap();

    let system_path = std::env::var_os("PATH").unwrap();
    let path =
        std::env::join_paths(std::iter::once(shims).chain(std::env::split_paths(&system_path)))
            .unwrap();
    let output = fixture
        .install_command("mac")
        .env("PATH", path)
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(42), "{output:?}");
    assert_eq!(output.stderr, b"Injected hook launcher chmod failure\n");
    for directory in [".local/bin", ".local/lib/agentmail"] {
        let remaining = fixture.home().join(directory).read_dir().unwrap();
        let remaining: Vec<_> = remaining.map(|entry| entry.unwrap().file_name()).collect();
        assert!(remaining.is_empty(), "{directory} contains {remaining:?}");
    }
}

#[test]
fn development_install_leaves_the_hook_installer_alone() {
    let fixture = Fixture::new();
    let path = fixture.command_path(HOOK_INSTALLER);
    fs::write(&path, CUSTOM_COMMAND).unwrap();

    let output = fixture.install("development");
    assert!(output.status.success(), "{output:?}");

    assert_eq!(fs::read(path).unwrap(), CUSTOM_COMMAND);
}

const CLIENT_CONFIG: &str = "\
MAC_SSH_HOST=mail.example.test
MAC_SSH_PORT=65535
MAC_IPV4=yes
MAC_SSH_KEY=/example/mac key
MAC_KNOWN_HOSTS=/example/mac hosts
CODEX_SSH_HOST=2001:db8::1
CODEX_SSH_PORT=1
CODEX_IPV4=no
CODEX_SSH_KEY=/example/development key
CODEX_KNOWN_HOSTS=/example/development hosts
";

fn select_config(platform: &str, contents: &str) -> Output {
    let directory =
        TemporaryDirectory::new(&std::env::temp_dir(), "agentmail-client-config-test.").unwrap();
    let config = directory.path().join("agentmail.conf");
    fs::write(&config, contents).unwrap();

    Command::new("sh")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args([
            "-c",
            r#"
set -eu
. ./deployment-config.sh
read_deployment_config "$2"
select_client_config "$1"
printf '%s\n' "$host" "$port" "$ipv4" "$key" "$known_hosts"
"#,
            "select-client-config",
            platform,
        ])
        .arg(config)
        .output()
        .unwrap()
}

#[test]
fn client_config_selects_platform_values_and_accepts_port_boundaries() {
    let mac = select_config("mac", CLIENT_CONFIG);
    assert!(mac.status.success(), "{mac:?}");
    assert_eq!(
        mac.stdout,
        b"mail.example.test\n65535\n--ipv4\n/example/mac key\n/example/mac hosts\n"
    );

    let development = select_config("development", CLIENT_CONFIG);
    assert!(development.status.success(), "{development:?}");
    assert_eq!(
        development.stdout,
        b"2001:db8::1\n1\n\n/example/development key\n/example/development hosts\n"
    );
}

#[test]
fn client_config_rejects_invalid_ssh_options() {
    let cases: &[(&str, &str, &[&str])] = &[
        (
            "SSH_HOST",
            "Invalid SSH host",
            &["", "-hostname", "mail example.test"],
        ),
        (
            "SSH_PORT",
            "Invalid SSH port",
            &["", "0", "02222", "100000000000000000000", "22x", "65536"],
        ),
        ("IPV4", "Set the IPv4 option to yes or no", &["true"]),
        (
            "SSH_KEY",
            "SSH key path must be an absolute path",
            &["relative/key"],
        ),
        (
            "KNOWN_HOSTS",
            "known_hosts path must be an absolute path",
            &["relative/hosts"],
        ),
    ];
    for (option, diagnostic, values) in cases {
        let prefix = format!("MAC_{option}=");
        let original = CLIENT_CONFIG
            .lines()
            .find(|line| line.starts_with(&prefix))
            .unwrap();
        for value in *values {
            let config = CLIENT_CONFIG.replace(original, &format!("{prefix}{value}"));
            let output = select_config("mac", &config);
            assert_eq!(
                output.status.code(),
                Some(1),
                "{option}={value:?}: {output:?}"
            );
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(stderr.contains(diagnostic), "{option}={value:?}: {stderr}");
            assert!(output.stdout.is_empty(), "{option}={value:?}: {output:?}");
        }
    }
}
