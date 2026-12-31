#!/usr/bin/env bash
# Test double for the external PikPak CLI. The Rust test supplies the JSON replies.
set -euo pipefail
root=${PIKPAK_DIR%/*}
# Bash 3.2 on macOS has no [[ -v ]]. Even an empty credential must be absent.
[[ $PIKPAK_NO_LOG == 1 && -z ${PIKPAK_TOKEN+x} && -z ${PIKPAK_CREDENTIALS+x} && -z ${PIKPAK_PAT_PATH+x} ]]
if [[ $1 == -F && $2 == json ]]; then
    shift 2
fi
# Linux transfer tests write concurrently. The macOS setup test makes a
# single call and has no system flock. A 0xff byte ends each UTF-8 record.
{
    if command -v flock >/dev/null 2>&1; then
        flock 9
    fi
    printf '%s\0' "$@" >&9
    printf '\377' >&9
} 9>>"$root/calls"

if [[ -e "$root/error" ]]; then
    cat "$root/error" >&2
    exit 1
fi

parent=''
token=''
for arg do
    case "$arg" in
        --parent=*) parent=${arg#*=} ;;
        --token=*) token=${arg#*=} ;;
        --output=*) output=${arg#*=} ;;
    esac
done

# Emit a bounded sequence so tests can pause and cancel a running CLI process.
if [[ -f "$root/reply-slow-transfer" && ( $1 == download || $1 == upload ) ]]; then
    for ((index=1; index<=24; index++)); do
        if [[ $1 == download ]]; then printf x >> "$output.part"; fi
        printf '%s' "$index" > "$root/observed"
        printf '{"bytes_transferred":%s,"total_bytes":24}\n' "$index"
        sleep 0.04
    done
    if [[ $1 == download ]]; then mv -- "$output.part" "$output"; fi
    printf '{}\n'
    exit 0
fi

case "$1" in
    download)
        printf '%s' "${!#}" > "$output.part"
        mv -- "$output.part" "$output"
        printf '{}\n'
        ;;
    ls) cat "$root/page-$parent|$token" ;;
    *)
        response="$root/reply-$1 ${2-}"
        if [[ -f $response ]]; then
            cat "$response"
        else
            printf '{}\n'
        fi
        ;;
esac
