"""Linux のユーザマネージャ上で, 配布する通知ユニットの依存関係を検証する."""

import os
from pathlib import Path
import re
import subprocess
import tempfile
import time


SOURCE = Path(__file__).resolve().with_name("agentmail-notify.service")


def systemctl(*args, check=True):
    result = subprocess.run(
        ["systemctl", "--user", *args], capture_output=True, text=True, timeout=20
    )
    if check and result.returncode:
        raise RuntimeError(f"systemctl {' '.join(args)}: {result.stderr.strip()}")
    return result


def invocation(unit):
    return systemctl("show", "--property=InvocationID", "--value", unit).stdout.strip()


def active(unit):
    return systemctl("is-active", "--quiet", unit, check=False).returncode == 0


def wait_for_active(unit):
    deadline = time.monotonic() + 20
    while time.monotonic() < deadline:
        if active(unit):
            return
        time.sleep(0.2)
    raise RuntimeError(f"最初のメール起動が失敗した後, {unit} が復旧しませんでした")


def exercise(root, unit_dir):
    mail, notify = (f"{root.name}-{suffix}.service" for suffix in ("mail", "notify"))
    mail_unit, notify_unit = unit_dir / mail, unit_dir / notify
    unit = SOURCE.read_text().replace("agentmail-mail.service", mail)
    unit = unit.replace("/usr/bin/systemctl --quiet", "/usr/bin/systemctl --user --quiet")
    unit = re.sub(r"^EnvironmentFile=.*\n", "", unit, flags=re.M)
    unit = re.sub(r"^ExecStart=.*$", f'ExecStart=/bin/sh "{root}/notify"', unit, flags=re.M)
    # テスト用シェルは準備完了の通知を systemd-notify に委譲する.
    unit = unit.replace("Type=notify\n", "Type=notify\nNotifyAccess=all\n")

    (root / "mail").write_text(
        'cd -- "$(dirname -- "$0")" || exit 1\n'
        'if [ ! -e attempt ]; then touch attempt; exec sleep 30; fi\n'
        'touch ready\n'
    )
    (root / "notify").write_text(
        'cd -- "$(dirname -- "$0")" || exit 1\n'
        'test -e ready || touch early\n'
        'systemd-notify --ready || exit 1\n'
        'exec sleep infinity\n'
    )

    try:
        with mail_unit.open("x") as file:
            file.write(
                "[Service]\nType=oneshot\nRemainAfterExit=yes\n"
                f'TimeoutStartSec=1s\nExecStart=/bin/sh "{root}/mail"\n'
            )
        with notify_unit.open("x") as file:
            file.write(unit)
        systemctl("daemon-reload")
        systemctl("start", "--no-block", notify)
        wait_for_active(notify)
        if (root / "early").exists() or not active(mail):
            raise RuntimeError("メールが非アクティブな間に通知が起動しました")
        print("PASS: メールの起動失敗後に通知が復旧しました", flush=True)

        mail_invocation = invocation(mail)
        systemctl("restart", notify)
        if not mail_invocation or not active(mail) or invocation(mail) != mail_invocation:
            raise RuntimeError("通知の再起動によってメールサービスが中断されました")
        print("PASS: 通知を再起動してもメールの実行が維持されました", flush=True)

        systemctl("stop", mail)
        notify_state = systemctl("show", "--property=ActiveState", "--value", notify).stdout.strip()
        if notify_state != "inactive":
            raise RuntimeError(f"メールを停止しても通知が {notify_state} のまま残りました")
        print("PASS: メールの停止により通知も停止しました", flush=True)
    finally:
        systemctl("stop", notify, mail, check=False)
        systemctl("reset-failed", notify, mail, check=False)
        mail_unit.unlink(missing_ok=True)
        notify_unit.unlink(missing_ok=True)
        systemctl("daemon-reload")


def main():
    runtime = os.environ.get("XDG_RUNTIME_DIR")
    if not runtime:
        raise RuntimeError("実行中の systemd ユーザマネージャがあるログインセッションから実行してください")
    systemctl("show-environment")
    unit_dir = Path(runtime) / "systemd" / "user"
    unit_dir.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="agentmail-notification-test-", dir="/tmp") as path:
        exercise(Path(path), unit_dir)


if __name__ == "__main__":
    try:
        main()
    except (RuntimeError, subprocess.TimeoutExpired) as error:
        raise SystemExit(f"FAIL: {error}") from error
