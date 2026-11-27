#!/usr/bin/env bash
# Reads this repository's issues from Gitea.
#
#   scripts/issues.sh                 open issues
#   scripts/issues.sh closed|all      closed or all issues
#   scripts/issues.sh 12              issue 12 with its comments
#
# Logs in with GITEA_TOKEN if it is set, and otherwise with the token in
# ~/.config/openiptv/gitea-token (one line, readable only by you). The token needs
# the read:issue and read:repository scopes. It is never put on the command line.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
remote=$(git -C "$root" remote get-url origin)
host=$(printf '%s' "$remote" | sed -E 's#^https?://([^/@]*@)?([^/]+)/.*#\2#')
path=$(printf '%s' "$remote" | sed -E 's#^https?://[^/]+/##; s#\.git$##')
base="https://$host/api/v1/repos/$path"

token_file="${XDG_CONFIG_HOME:-$HOME/.config}/openiptv/gitea-token"
token="${GITEA_TOKEN:-}"
if [ -z "$token" ] && [ -r "$token_file" ]; then
    token=$(tr -d '[:space:]' < "$token_file")
fi
[ -n "$token" ] || { echo "No Gitea token. Set GITEA_TOKEN or write one to $token_file." >&2; exit 1; }

api() { # path after the repository. The login goes through a config on stdin.
    printf 'header = "Authorization: token %s"\n' "$token" | curl -fsS -K - "$base/$1"
}

python=python3
python3 -c "" >/dev/null 2>&1 || python=python

arg=${1:-open}
case "$arg" in
    open|closed|all)
        page=1
        while :; do
            batch=$(api "issues?type=issues&state=$arg&limit=50&page=$page")
            count=$(printf '%s' "$batch" | "$python" -c 'import json,sys; print(len(json.load(sys.stdin)))')
            printf '%s' "$batch" | "$python" -c '
import json, sys
for i in json.load(sys.stdin):
    labels = ", ".join(l["name"] for l in i.get("labels") or [])
    extra = f"  [{labels}]" if labels else ""
    n, state, day, title = i["number"], i["state"], i["updated_at"][:10], i["title"]
    print(f"#{n:<4} {state:<6} {day}  {title}{extra}")'
            [ "$count" -eq 50 ] || break
            page=$((page + 1))
        done
        ;;
    *[!0-9]*|'')
        echo "Usage: $0 [open|closed|all|<number>]" >&2
        exit 2
        ;;
    *)
        issue=$(api "issues/$arg")
        comments=$(api "issues/$arg/comments")
        "$python" -c '
import json, sys
i, comments = json.loads(sys.argv[1]), json.loads(sys.argv[2])
labels = ", ".join(l["name"] for l in i.get("labels") or [])
n, title, state, who, day = i["number"], i["title"], i["state"], i["user"]["login"], i["created_at"][:10]
print(f"#{n} {title}")
print(f"{state}, opened by {who} on {day}" + (f", labels: {labels}" if labels else ""))
print()
print(i.get("body") or "(no description)")
for c in comments:
    print()
    who, day = c["user"]["login"], c["created_at"][:10]
    print(f"--- {who} on {day}")
    print(c.get("body") or "")' "$issue" "$comments"
        ;;
esac
