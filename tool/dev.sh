#!/usr/bin/env bash
# Linux development entry point. Local SDK paths remain outside Git.
set -euo pipefail
transque_dev_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
if [[ "$(uname -s)" != Linux ]]; then
    printf '%s\n' 'This entry point requires Linux or WSL.' >&2
    exit 1
fi
if [[ -f "$transque_dev_root/.toolchains/env.sh" ]]; then
    # shellcheck source=/dev/null
    source "$transque_dev_root/.toolchains/env.sh"
fi
# Keep Windows PATH imports out of this process without changing WSL settings.
IFS=: read -r -a transque_dev_paths <<< "$PATH"
transque_dev_linux_paths=()
for transque_dev_path in "${transque_dev_paths[@]}"; do
    case "$transque_dev_path" in
        /mnt/[a-z]/*|'') ;;
        *) transque_dev_linux_paths+=("$transque_dev_path") ;;
    esac
done
PATH="$(IFS=:; printf '%s' "${transque_dev_linux_paths[*]}")"
export PATH
transque_dev_python="$(command -v python3 || command -v python)"
case "$transque_dev_python" in
    /mnt/[a-z]/*|*.exe|*.bat|*.cmd)
        printf '%s\n' 'Use a Linux Python executable.' >&2
        exit 1
        ;;
esac
exec "$transque_dev_python" "$transque_dev_root/tool/linux_dev.py" "$@"
