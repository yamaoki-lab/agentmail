const MAIL: &str = "agentmail-mail.service";
const NOTIFY_UNIT: &str = include_str!("../agentmail-notify.service");

fn values(section: &str, directive: &str) -> Vec<&'static str> {
    let mut current_section = "";
    let mut values = Vec::new();
    for line in NOTIFY_UNIT.lines().map(str::trim) {
        if let Some(heading) = line
            .strip_prefix('[')
            .and_then(|line| line.strip_suffix(']'))
        {
            current_section = heading;
        } else if current_section == section {
            if let Some((key, value)) = line.split_once('=') {
                if key.trim() == directive {
                    values.push(value.trim());
                }
            }
        }
    }
    values
}

fn lists_mail(directive: &str) -> bool {
    values("Unit", directive)
        .iter()
        .flat_map(|value| value.split_whitespace())
        .any(|unit| unit == MAIL)
}

#[test]
fn notification_retries_after_mail_startup_failure() {
    for directive in ["Requires", "BindsTo", "Requisite"] {
        assert!(
            !lists_mail(directive),
            "{directive} must not turn a failed mail start into a dependency failure"
        );
    }
    assert!(
        lists_mail("Wants"),
        "通知の起動ごとにメールの起動を要求しなければなりません"
    );
    assert!(
        lists_mail("After"),
        "準備状態の確認はメールの起動ジョブを待たなければなりません"
    );
    assert_eq!(
        values("Service", "ExecStartPre"),
        ["/usr/bin/systemctl --quiet is-active agentmail-mail.service"]
    );
    assert_eq!(values("Service", "Restart"), ["always"]);
    assert_eq!(
        values("Service", "RestartSec"),
        ["5s"],
        "rapid retries after mail startup failures can exhaust the systemd start limit"
    );
}

#[test]
fn stopping_mail_also_stops_notifications() {
    assert!(
        lists_mail("PartOf"),
        "明示的なメールの停止によって通知も停止しなければなりません"
    );
}
