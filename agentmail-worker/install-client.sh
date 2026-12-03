#!/bin/sh
set -eu
umask 077
source_dir=$(CDPATH='' cd "$(dirname "$0")" && pwd)
. "$source_dir/deployment-config.sh"

case "$#:${1:-}" in
    2:mac|2:development|3:mac|3:development) ;;
    *) echo 'Usage: install-client.sh mac|development CONFIG [BINARY_DIRECTORY]' >&2; exit 2 ;;
esac
read_deployment_config "$2"
select_client_config "$1"
binary_directory=${3:-"$source_dir/target/release"}
binary_names="agentmail-ssh agentmail-hook"
if [ "$1" = mac ]; then
    binary_names="$binary_names agentmail-install-claude-hooks"
fi
for name in $binary_names; do
    if [ ! -f "$binary_directory/$name" ] || [ ! -x "$binary_directory/$name" ]; then
        printf 'Missing executable: %s/%s\n' "$binary_directory" "$name" >&2
        exit 1
    fi
done
for path in "$key" "$known_hosts"; do
    if [ ! -f "$path" ] || [ ! -r "$path" ]; then
        printf 'Cannot read required file: %s\n' "$path" >&2
        exit 1
    fi
done

command_dir="$HOME/.local/bin"
client_dir="$HOME/.local/lib/agentmail"
command_path="$command_dir/agentmail"
marker='# Installed by agentmail install-client.sh'
check_command_path() {
    if [ -L "$1" ] ||
        { [ -e "$1" ] && { [ ! -f "$1" ] || ! grep -Fxq "$marker" "$1"; }; }; then
        printf 'Existing command at %s. Move it before installing.\n' "$1" >&2
        exit 1
    fi
}

check_command_path "$command_path"
if [ "$1" = mac ]; then
    hook_installer_path="$command_dir/agentmail-install-claude-hooks"
    check_command_path "$hook_installer_path"
fi

mkdir -p "$command_dir" "$client_dir"
stage=$(mktemp -d "$client_dir/.install.XXXXXXXX")
wrapper=
hook_wrapper=
trap '
    rm -rf -- "$stage"
    if [ -n "$wrapper" ]; then rm -f -- "$wrapper"; fi
    if [ -n "$hook_wrapper" ]; then rm -f -- "$hook_wrapper"; fi
' EXIT
for name in $binary_names; do
    install -m 700 "$binary_directory/$name" "$stage/$name"
    if [ "$name" != agentmail-hook ] && ! "$stage/$name" --help >/dev/null; then
        printf 'Cannot execute %s on this machine\n' "$name" >&2
        exit 1
    fi
done
install -m 600 "$known_hosts" "$stage/known-hosts"
wrapper=$(mktemp "$command_dir/.agentmail.XXXXXXXX")
{
    printf '%s\n' '#!/bin/sh' "$marker"
    printf 'exec "$HOME/.local/lib/agentmail/agentmail-ssh" --host %s --port %s %s --key %s' \
        "$(shell_quote "$host")" "$port" "$ipv4" "$(shell_quote "$key")"
    printf '%s\n' ' --known-hosts "$HOME/.local/lib/agentmail/known-hosts" "$@"'
} > "$wrapper"
chmod 700 "$wrapper"

if [ "$1" = mac ]; then
    # Like agentmail, the public command carries the installer marker.
    hook_wrapper=$(mktemp "$command_dir/.agentmail-install-claude-hooks.XXXXXXXX")
    printf '%s\n' '#!/bin/sh' "$marker" \
        'exec "$HOME/.local/lib/agentmail/agentmail-install-claude-hooks" "$@"' > "$hook_wrapper"
    chmod 700 "$hook_wrapper"
fi

for name in $binary_names; do
    mv -f -- "$stage/$name" "$client_dir/"
done
mv -f -- "$stage/known-hosts" "$client_dir/"
if [ "$1" = mac ]; then
    mv -f -- "$hook_wrapper" "$hook_installer_path"
fi
mv -f -- "$wrapper" "$command_path"
printf 'Installed: %s\n' "$command_path"
