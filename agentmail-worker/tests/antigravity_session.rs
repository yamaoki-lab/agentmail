use agentmail_worker::{runtime::TemporaryDirectory, DATA_DIRECTORY};
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

const FIRST: &str = "11111111-1111-1111-1111-111111111111";
const SECOND: &str = "22222222-2222-2222-2222-222222222222";

fn client(home: &Path, directory: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_agentmail-ssh"));
    command
        .current_dir(directory)
        .env("HOME", home)
        .env("PATH", home.join("bin"))
        .env_remove("CODEX_THREAD_ID")
        .env_remove("CLAUDE_CODE_SESSION_ID")
        .env_remove("ANTIGRAVITY_CONVERSATION_ID")
        .env_remove("ANTIGRAVITY_ROOT_CONVERSATION_ID")
        .args(["--key", "fallback-key", "--known-hosts", "known-hosts"]);
    command
}

#[test]
fn scopes_from_one_project_use_separate_keys_across_working_directories() {
    let fixture = TemporaryDirectory::new(&std::env::temp_dir(), "agentmail-antigravity.").unwrap();
    let home = fixture.path();
    for dir in ["bin", "repo-a", "repo-b"] {
        fs::create_dir(home.join(dir)).unwrap();
    }
    let ssh = home.join("bin/ssh");
    fs::write(
        &ssh,
        "#!/bin/sh\nwhile [ \"$1\" != -i ]; do shift; done\nprintf '%s\\n' \"$2\"\nfor arg do last=$arg; done\nprintf '%s\\n' \"$last\"\n",
    )
    .unwrap();
    fs::set_permissions(ssh, fs::Permissions::from_mode(0o700)).unwrap();
    let data = home.join(DATA_DIRECTORY);
    fs::create_dir_all(data.join("sessions")).unwrap();
    for (uuid, mailbox) in [(FIRST, "implementation"), (SECOND, "coordinator")] {
        let scope = format!("antigravity-{uuid}");
        let key_dir = data.join("keys").join(&scope);
        fs::create_dir_all(&key_dir).unwrap();
        let key = key_dir.join("id_ed25519");
        fs::write(&key, "").unwrap();
        fs::write(data.join("sessions").join(scope), format!("{mailbox}\n")).unwrap();
        for directory in ["repo-a", "repo-b"] {
            let output = client(home, &home.join(directory))
                .env("ANTIGRAVITY_PROJECT_ID", "same-project")
                .env("ANTIGRAVITY_ROOT_CONVERSATION_ID", uuid)
                .env(
                    "ANTIGRAVITY_CONVERSATION_ID",
                    "44444444-4444-4444-4444-444444444444",
                )
                .arg("whoami")
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            let stdout = String::from_utf8(output.stdout).unwrap();
            let mut lines = stdout.lines();
            assert_eq!(lines.next(), key.to_str());
            let hex = lines
                .next()
                .unwrap()
                .strip_prefix("agentmail-session-v1 ")
                .unwrap();
            let bytes: Vec<u8> = hex
                .as_bytes()
                .chunks_exact(2)
                .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
                .collect();
            let request: Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(
                request,
                json!({
                    "scope": {"identity": mailbox, "tool": "antigravity", "uuid": uuid},
                    "request": {"operation": "whoami"}
                })
            );
        }
    }

    for (uuid, other_id, expected) in [
        ("invalid", None, "invalid conversation UUID"),
        ("", None, "invalid conversation UUID"),
        (FIRST, Some(SECOND), "more than one conversation ID"),
        (
            "33333333-3333-3333-3333-333333333333",
            None,
            "session is not configured",
        ),
    ] {
        let mut command = client(home, &home.join("repo-a"));
        command.env("ANTIGRAVITY_ROOT_CONVERSATION_ID", uuid);
        if let Some(other_id) = other_id {
            command.env("CODEX_THREAD_ID", other_id);
        }
        let output = command.arg("whoami").output().unwrap();
        assert!(!output.status.success(), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(expected),
            "{output:?}"
        );
    }

    let output = client(home, &home.join("repo-a"))
        .env("ANTIGRAVITY_ROOT_CONVERSATION_ID", FIRST)
        .args(["--antigravity-conversation-id", SECOND, "whoami"])
        .output()
        .unwrap();
    assert!(!output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("does not match"));

    for output in [
        client(home, &home.join("repo-a"))
            .args(["--antigravity-conversation-id", FIRST, "whoami"])
            .output()
            .unwrap(),
        client(home, &home.join("repo-a"))
            .env("ANTIGRAVITY_CONVERSATION_ID", FIRST)
            .arg("whoami")
            .output()
            .unwrap(),
    ] {
        assert!(output.status.success(), "{output:?}");
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert!(stdout
            .lines()
            .next()
            .unwrap()
            .contains(&format!("antigravity-{FIRST}")));
    }
}
