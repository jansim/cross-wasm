#!/usr/bin/env bash
# Mirror the latest release build of each firmware in web/firmwares.json into
# web/firmware/<id>/, next to a latest.json ({tag, name}) the page reads.
# Browsers can't download GitHub release assets cross-origin, so the Pages
# deployment serves copies (see .github/workflows/pages.yml).
#
#   tools/mirror-firmware.sh plan PLAN    look up each latest release; write
#                                         "id<TAB>repo<TAB>tag<TAB>asset" lines
#   tools/mirror-firmware.sh fetch PLAN   download what web/firmware/ lacks
#
# Needs gh (with GH_TOKEN) and jq. A firmware whose lookup or download fails
# is skipped with a warning; the others are still mirrored.
set -uo pipefail
cd "$(dirname "$0")/.."

cmd=${1:-}
plan=${2:-}
[ -n "$cmd" ] && [ -n "$plan" ] || { echo "usage: $0 plan|fetch PLAN" >&2; exit 2; }
list=web/firmwares.json
out=web/firmware

case "$cmd" in
plan)
  : > "$plan"
  jq -c '.firmwares[]' "$list" | while read -r fw; do
    id=$(jq -r .id <<<"$fw")
    repo=$(jq -r .repo <<<"$fw")
    if ! rel=$(gh api "repos/$repo/releases/latest" 2>/dev/null); then
      echo "::warning::$id: no latest release found in $repo"
      continue
    fi
    tag=$(jq -r .tag_name <<<"$rel")
    # the first pattern that matches any asset wins
    name=$(jq -r --argjson pats "$(jq -c .asset <<<"$fw")" '
      [.assets[].name] as $names
      | [$pats[] as $p | $names[] | select(test($p))][0] // empty' <<<"$rel")
    if [ -z "$name" ]; then
      echo "::warning::$id: release $tag of $repo has no asset matching $(jq -c .asset <<<"$fw")"
      continue
    fi
    printf '%s\t%s\t%s\t%s\n' "$id" "$repo" "$tag" "$name" >> "$plan"
    echo "$id: $repo $tag $name"
  done
  ;;
fetch)
  mkdir -p "$out"
  while IFS=$'\t' read -r id repo tag name; do
    dir="$out/$id"
    mkdir -p "$dir"
    if [ ! -f "$dir/$name" ]; then
      tmp=$(mktemp -d)
      if gh release download "$tag" --repo "$repo" --pattern "$name" --dir "$tmp" --clobber \
          && [ -f "$tmp/$name" ]; then
        # drop the previous release's build, then put the new one in place
        find "$dir" -mindepth 1 -maxdepth 1 -name '*.bin' -delete
        mv "$tmp/$name" "$dir/$name"
      else
        echo "::warning::$id: could not download $name from $repo $tag"
        rm -rf "$tmp"
        continue
      fi
      rm -rf "$tmp"
    fi
    jq -n --arg tag "$tag" --arg name "$name" '{tag: $tag, name: $name}' > "$dir/latest.json"
    echo "$id: $(cat "$dir/latest.json")"
  done < "$plan"
  ;;
*)
  echo "usage: $0 plan|fetch PLAN" >&2; exit 2 ;;
esac
