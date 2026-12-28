#!/usr/bin/env bash
# Test double for the external PikPak CLI. The Rust test supplies the JSON replies.
set -euo pipefail
root=${PIKPAK_DIR%/*}
[[ $PIKPAK_NO_LOG == 1 && ! -v PIKPAK_TOKEN && ! -v PIKPAK_CREDENTIALS && ! -v PIKPAK_PAT_PATH ]]
if [[ $1 == -F && $2 == json ]]; then
    shift 2
fi
# Keep concurrent calls separate. An argument cannot contain NUL, and all test
# arguments are UTF-8, so 0xff is available to terminate a record.
{
    flock 9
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
