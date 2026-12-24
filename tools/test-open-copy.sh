#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
# SPDX-License-Identifier: Apache-2.0
# softes664-scope: capture and visualization tool of softes664
# Tests of tools/open-copy.sh and tools/leak-scan.sh on a fixture git repository in a temp dir:
# 1. an allowlisted file (at the root, below the root, in a folder entry) is kept, an unlisted
#    tracked file and an untracked file are dropped; a non-empty output dir is refused;
# 2. a bad allowlist (missing, duplicate, nested, empty folder, non-canonical, naming nothing), a
#    name that is no commit and a commit without public-paths.txt are refused, and nothing is
#    written;
# 3. planted private addresses, home paths, self-hosted and mDNS hosts and a site-specific hit are
#    each refused with file:line and without the matched text, in file content, in a path name
#    and in a link target;
# 4. the project's placeholders (/srv/scope, user@bench-host, RFC 5737 addresses, the locally
#    administered MAC) and its own name pass the real tools/leak-patterns.txt;
# 5. the scan's exit status: 3 when --no-extra or --no-gitleaks leaves it incomplete, 1 when the
#    site-specific file or gitleaks is missing or gitleaks finds something, 0 only for a full
#    clean scan, 2 for a usage error, a tree with no file, a failing find or sort, or a pattern
#    grep cannot run (in file content, and in path names and link targets of a links-only tree);
# 6. the open patterns skip the scan's own files; the site-specific patterns do not.
# Every case builds its own input. The planted values are put together at run time, so this file
# holds none of them whole. Runs offline; gitleaks is replaced by a stand-in, so whether gitleaks
# finds a credential is gitleaks' own test, not this one.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
failed=0
fail() { echo "FAIL: $*" >&2; failed=1; }
pass() { echo "ok: $*"; }

# Planted values, built so that no line of this file holds one.
h=home
u=Users
closed_word="closed-name-""4711"

repo=$tmp/repo
mkdir -p "$repo/tools" "$repo/bench" "$repo/src/sub" "$repo/docs/private" "$repo/closed" "$tmp/bin"
for f in open-copy.sh leak-scan.sh leak-patterns.txt; do
    cp "$root/tools/$f" "$repo/tools/$f" 2>/dev/null || fail "tools/$f is missing"
done
printf 'closed-name-[0-9]+\n' >"$repo/bench/leak-extra.txt"
git -C "$repo" init -q -b main
git -C "$repo" config user.email fixture@example.org
git -C "$repo" config user.name fixture
git -C "$repo" config commit.gpgsign false

echo "open readme for softes664-scope" >"$repo/README.md"
echo "fn main() {}" >"$repo/src/main.rs"
echo "mod sub;" >"$repo/src/sub/mod.rs"
echo 'target = "user@bench-host"' >"$repo/bench/bench.example.toml"
echo "closed notes" >"$repo/closed/notes.md"
echo "closed root file" >"$repo/CLOSED.md"
echo "guide" >"$repo/docs/guide.md"
echo "closed notes" >"$repo/docs/private/notes.md"
base_list='src/
docs/guide.md
bench/bench.example.toml
README.md
public-paths.txt'
printf '# fixture allowlist\n%s\n' "$base_list" >"$repo/public-paths.txt"
git -C "$repo" add README.md src docs bench/bench.example.toml closed CLOSED.md public-paths.txt
git -C "$repo" commit -qm fixture
echo "untracked" >"$repo/src/untracked.rs"

# Stand-ins for gitleaks: one that finds nothing, one that finds something.
printf '#!/bin/sh\nexit 0\n' >"$tmp/bin/gitleaks-clean"
printf '#!/bin/sh\nexit 1\n' >"$tmp/bin/gitleaks-finds"
chmod +x "$tmp/bin/gitleaks-clean" "$tmp/bin/gitleaks-finds"

# Runs a command, keeping its status and output (stdout and stderr) in $status and $out.
run() {
    set +e
    out=$("$@" 2>&1)
    status=$?
    set -e
}
copy() { run "$repo/tools/open-copy.sh" "$@"; }
scan() { run "$repo/tools/leak-scan.sh" "$@"; }
# newdir NAME: an empty directory of its own for one case.
newdir() {
    d=$tmp/case-$1
    rm -rf "$d"
    mkdir -p "$d"
}
# empty_or_absent DIR
empty_or_absent() { [ ! -e "$1" ] || [ -z "$(ls -A "$1")" ]; }

# 1. kept and dropped
copy --no-gitleaks HEAD "$tmp/out1"
if [ "$status" -eq 3 ] && [ -f "$tmp/out1/README.md" ] && [ -f "$tmp/out1/src/main.rs" ] &&
    [ -f "$tmp/out1/src/sub/mod.rs" ] && [ -f "$tmp/out1/bench/bench.example.toml" ] &&
    [ -f "$tmp/out1/docs/guide.md" ] && [ -f "$tmp/out1/public-paths.txt" ]; then
    pass "allowlisted files kept"
else
    fail "allowlisted files: status $status, output: $out"
fi
if [ ! -e "$tmp/out1/closed" ] && [ ! -e "$tmp/out1/docs/private" ] &&
    [ ! -e "$tmp/out1/CLOSED.md" ] &&
    [ ! -e "$tmp/out1/src/untracked.rs" ] && [ ! -e "$tmp/out1/tools" ]; then
    pass "unlisted and untracked files dropped"
else
    fail "unlisted or untracked file in the open tree: $(cd "$tmp/out1" 2>/dev/null && find . -type f)"
fi
newdir nonempty
echo x >"$d/keep"
copy --no-gitleaks HEAD "$d"
if [ "$status" -eq 1 ] && [[ $out == *"not empty"* ]] && [ "$(ls -A "$d")" = keep ]; then
    pass "a non-empty output dir is refused"
else
    fail "non-empty output dir: status $status, output: $out"
fi

# 2. bad allowlists, each committed on a branch of its own; refused with the entry named, nothing
# written. bad_list NAME EXPECTED BODY
bad_list() {
    local name=$1 expect=$2 body=$3
    git -C "$repo" checkout -q -b "$name" main
    printf '%s\n' "$body" >"$repo/public-paths.txt"
    git -C "$repo" commit -qam "$name"
    git -C "$repo" checkout -q main
    copy --no-gitleaks "$name" "$tmp/out-$name"
    if [ "$status" -eq 1 ] && [[ $out == *"$expect"* ]] && empty_or_absent "$tmp/out-$name"; then
        pass "allowlist '$name' refused"
    else
        fail "allowlist '$name': status $status, output: $out"
    fi
}
bad_list missing docs/absent.md "$base_list"$'\n'docs/absent.md
bad_list empty_folder nothere/ "$base_list"$'\n'nothere/
bad_list duplicate "duplicate entry: README.md" "$base_list"$'\n'README.md
bad_list nested_file "nested entry: src/main.rs" "$base_list"$'\n'src/main.rs
bad_list nested_dir "nested entry: src/sub/" "$base_list"$'\n'src/sub/
bad_list dot_slash "'./CLOSED.md'" "$base_list"$'\n'./CLOSED.md
bad_list absolute "'/CLOSED.md'" "$base_list"$'\n'/CLOSED.md
bad_list dot_dot "'src/../CLOSED.md'" "$base_list"$'\n'src/../CLOSED.md
bad_list double_slash "'src//main.rs'" "$base_list"$'\n'src//main.rs
bad_list space "'CLOSED.md '" "$base_list"$'\n''CLOSED.md '
bad_list backslash "'src\\main.rs'" "$base_list"$'\n''src\main.rs'
bad_list names_nothing "names nothing" '# only a comment'

copy --no-gitleaks no-such-ref "$tmp/out-noref"
if [ "$status" -eq 1 ] && [[ $out == *"not a commit"* ]] && empty_or_absent "$tmp/out-noref"; then
    pass "a name that is no commit is refused"
else
    fail "no commit: status $status, output: $out"
fi
git -C "$repo" checkout -q -b no_list main
git -C "$repo" rm -q public-paths.txt
git -C "$repo" commit -qm no_list
git -C "$repo" checkout -q main
copy --no-gitleaks no_list "$tmp/out-nolist"
if [ "$status" -eq 1 ] && [[ $out == *"no public-paths.txt"* ]] && empty_or_absent "$tmp/out-nolist"; then
    pass "a commit without public-paths.txt is refused"
else
    fail "no public-paths.txt: status $status, output: $out"
fi

# 3. planted leaks, each in a tree of its own: refused with file:line, the value not printed.
# plant LABEL VALUE LINE: the third line of src/file.txt is LINE, which holds VALUE.
plant() {
    local label=$1 value=$2 line=$3
    newdir "plant-${label// /-}"
    mkdir -p "$d/src"
    printf 'line one\nline two\n%s\n' "$line" >"$d/src/file.txt"
    scan --no-gitleaks "$d"
    if [ "$status" -eq 1 ] && [[ $out == *src/file.txt:3:* && $out != *"$value"* ]]; then
        pass "$label refused with file:line, value not printed"
    else
        fail "$label: status $status, output: $out"
    fi
}
v="192.168"".7.9" && plant "private address 192.168" "$v" "addr = \"$v\""
v="172.20"".1.2" && plant "private address 172.16/12" "$v" "peer $v:9"
plant "a value at column 1" "$v" "$v"
v="/$h/someone/work" && plant "home path" "$v" "log = \"$v/x.log\""
v="/$u/Someone/x" && plant "Mac home path" "$v" "open $v"
v="file:///$u/alice/x" && plant "home path in a file URL" "$v" "see $v"
v="-L/$u/alice/lib" && plant "home path after -L" "$v" "cc $v"
v="C:\\$u\\alice" && plant "Windows home path" "$v" "dir $v"
v="GI""TEA.example.org" && plant "upper-case Gitea host" "$v" "url = https://$v/x"
v="bench""box.local" && plant "local host" "$v" "ssh $v"
v="$closed_word" && plant "site-specific pattern" "$v" "name = $v"

newdir path
mkdir -p "$d/$closed_word"
echo "clean" >"$d/$closed_word/a.txt"
scan --no-gitleaks "$d"
if [ "$status" -eq 1 ] && [[ $out == *"path name"* ]]; then
    pass "site-specific pattern in a path name refused"
else
    fail "pattern in a path: status $status, output: $out"
fi
newdir link
echo "clean" >"$d/a.txt"
ln -s "/$h/someone/notes" "$d/notes"
scan --no-gitleaks "$d"
if [ "$status" -eq 1 ] && [[ $out == *"link target of notes"* ]]; then
    pass "home path in a link target refused"
else
    fail "link target: status $status, output: $out"
fi

git -C "$repo" checkout -q -b leak main
printf 'docs\nsee %s\n' "/$h/someone/work" >"$repo/docs/guide.md"
git -C "$repo" commit -qam leak
git -C "$repo" checkout -q main
copy --no-gitleaks leak "$tmp/out-leak"
if [ "$status" -eq 1 ] && [[ $out == *docs/guide.md:2* ]]; then
    pass "open-copy.sh refuses a tree with a leak"
else
    fail "open-copy.sh on a leak: status $status, output: $out"
fi

# 4. placeholders and the project's name pass
# clean_tree: a new tree that holds only placeholders.
clean_tree() {
    newdir "$1"
    mkdir -p "$d/docs"
    cat >"$d/docs/clean.md" <<'CLEAN'
softes664-scope writes /srv/scope/board-run.lock and ~/work/scope/agent.toml.
Deploy with tools/deploy-agent.sh user@bench-host; wake 02:00:00:00:00:01 via 192.0.2.255:9.
Test peers 198.51.100.7 and 203.0.113.20; VL addresses 10.0.0.1 and 224.224.0.17.
Paths: /usr/local/bin, $HOME/.cargo, ~/Library, $work/home/capture, https://github.com/OWNER/x.
Library code: `foo.local_time()`, `thread_local!`.
CLEAN
}
clean_tree placeholders
GITLEAKS=$tmp/bin/gitleaks-clean scan "$d"
if [ "$status" -eq 0 ] && [[ $out == *"leak scan: clean"* ]]; then
    pass "placeholders and the project's name pass, a full scan reports clean"
else
    fail "placeholders: status $status, output: $out"
fi

# 5. exit status of incomplete, failed and broken scans
clean_tree incomplete
scan --no-gitleaks "$d"
if [ "$status" -eq 3 ] && [[ $out != *"leak scan: clean"* ]]; then
    pass "--no-gitleaks: status 3, never a clean scan"
else
    fail "--no-gitleaks: status $status, output: $out"
fi
GITLEAKS=$tmp/bin/gitleaks-clean scan --no-extra "$d"
if [ "$status" -eq 3 ] && [[ $out != *"leak scan: clean"* ]]; then
    pass "--no-extra: status 3, never a clean scan"
else
    fail "--no-extra: status $status, output: $out"
fi
copy --no-extra --no-gitleaks HEAD "$tmp/out-incomplete"
if [ "$status" -eq 3 ] && [ -f "$tmp/out-incomplete/README.md" ]; then
    pass "open-copy.sh passes status 3 on"
else
    fail "open-copy.sh incomplete: status $status, output: $out"
fi
scan --extra "$tmp/no-such-file" --no-gitleaks "$d"
if [ "$status" -eq 1 ] && [[ $out == *no-such-file* ]]; then
    pass "a missing site-specific pattern file is refused"
else
    fail "missing pattern file: status $status, output: $out"
fi
newdir extra-flag
printf 'line\nname = %s\n' "$closed_word" >"$d/a.txt"
printf 'closed-name-[0-9]+\n' >"$tmp/other-extra.txt"
scan --extra "$tmp/other-extra.txt" --no-gitleaks "$d"
if [ "$status" -eq 1 ] && [[ $out == *a.txt:2:* && $out == *other-extra.txt:1* ]]; then
    pass "--extra names the site-specific pattern file"
else
    fail "--extra: status $status, output: $out"
fi
clean_tree gitleaks
GITLEAKS=$tmp/bin/no-such-gitleaks scan "$d"
if [ "$status" -eq 1 ] && [[ $out == *"gitleaks not found"* ]]; then
    pass "missing gitleaks refused"
else
    fail "missing gitleaks: status $status, output: $out"
fi
GITLEAKS=$tmp/bin/gitleaks-finds scan "$d"
if [ "$status" -eq 1 ] && [[ $out == *"gitleaks reports a finding"* ]]; then
    pass "a gitleaks finding refused"
else
    fail "gitleaks finding: status $status, output: $out"
fi
printf 'closed-name-(\n' >"$tmp/bad-regex.txt"
scan --extra "$tmp/bad-regex.txt" --no-gitleaks "$d"
if [ "$status" -eq 2 ] && [[ $out == *"grep failed on"* && $out != *clean* ]]; then
    pass "an invalid pattern stops the scan with status 2"
else
    fail "invalid pattern: status $status, output: $out"
fi
newdir links-only
ln -s "elsewhere" "$d/a-link"
scan --extra "$tmp/bad-regex.txt" --no-gitleaks "$d"
if [ "$status" -eq 2 ] && [[ $out == *"grep failed on"* && $out != *clean* ]]; then
    pass "an invalid pattern on a tree of links only: status 2"
else
    fail "invalid pattern, links only: status $status, output: $out"
fi
# A find or sort that fails after a partial list (a stand-in on PATH) stops the scan.
clean_tree partial-list
for tool in find sort; do
    mkdir -p "$tmp/bin-$tool"
    printf '#!/bin/sh
%s "$@"
exit 1
' "$(command -v "$tool")" >"$tmp/bin-$tool/$tool"
    chmod +x "$tmp/bin-$tool/$tool"
    PATH=$tmp/bin-$tool:$PATH scan --no-gitleaks "$d"
    if [ "$status" -eq 2 ] && [[ $out == *"cannot list"* && $out != *clean* ]]; then
        pass "a failing $tool stops the scan with status 2"
    else
        fail "failing $tool: status $status, output: $out"
    fi
done
newdir empty
scan --no-gitleaks "$d"
if [ "$status" -eq 2 ] && [[ $out == *"no file to scan"* ]]; then
    pass "a tree with no file: status 2"
else
    fail "empty tree: status $status, output: $out"
fi
for args in "$tmp/no-such-dir" "" "--bogus $tmp" "$tmp $tmp" "--extra"; do
    # shellcheck disable=SC2086 # the cases are word lists
    scan --no-gitleaks $args
    if [ "$status" -eq 2 ]; then
        pass "usage or input error '${args//$tmp/TMP}': status 2"
    else
        fail "usage error '$args': status $status, output: $out"
    fi
done

# 6. the open patterns skip the scan's own files; the site-specific ones scan them
clean_tree own
mkdir -p "$d/tools"
cp "$repo/tools/leak-patterns.txt" "$repo/tools/leak-scan.sh" "$d/tools/"
printf 'x=%s\n' "/$h/someone/work" >"$d/tools/test-open-copy.sh"
scan --no-gitleaks "$d"
if [ "$status" -eq 3 ]; then
    pass "the open patterns skip the scan's own files"
else
    fail "own files: status $status, output: $out"
fi
printf 'x=%s\n' "$closed_word" >>"$d/tools/test-open-copy.sh"
scan --no-gitleaks "$d"
if [ "$status" -eq 1 ] && [[ $out == *tools/test-open-copy.sh:2:* ]]; then
    pass "the site-specific patterns scan the scan's own files"
else
    fail "own files, site-specific: status $status, output: $out"
fi

if [ "$failed" -ne 0 ]; then
    echo "test-open-copy: FAILED" >&2
    exit 1
fi
echo "test-open-copy: all passed"
