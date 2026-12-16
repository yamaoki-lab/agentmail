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
    assert!(
        !lists_mail("Requires"),
        "a failed mail start must not cancel the notification start"
    );
    assert!(
        lists_mail("Wants"),
        "each notification start must request a mail start"
    );
    assert!(
        lists_mail("After"),
        "the readiness check must wait for the mail start job"
    );
    assert_eq!(
        values("Service", "ExecStartPre"),
        ["/usr/bin/systemctl --quiet is-active agentmail-mail.service"]
    );
    assert_eq!(values("Service", "Restart"), ["always"]);
}

#[test]
fn stopping_mail_also_stops_notifications() {
    assert!(
        lists_mail("PartOf"),
        "an explicit mail stop must stop notifications"
    );
}
