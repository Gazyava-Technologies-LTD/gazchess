#!/usr/bin/env bash
# Called only by the publish job, after both platform verifiers passed.
set -euo pipefail

tag="${RELEASE_TAG:?missing release tag}"
repo="${GITHUB_REPOSITORY:?missing repository}"
commit="$(git rev-parse HEAD)"
[[ "$commit" == "$GITHUB_SHA" ]] || { echo "Wrong checkout" >&2; exit 1; }
git merge-base --is-ancestor HEAD origin/main
base="repos/$repo"
notes=(python -B native/release/notes.py)
args=(--tag "$tag" --commit "$commit" --releases releases.json)
create=(--verify-tag --draft --title "GazChess $tag" --notes "Preparing verified downloads")
publish=(--draft=false)
if [[ "$tag" == nightly-* ]]; then
    [[ "$GITHUB_REF" == refs/heads/main ]]
    [[ "$GITHUB_EVENT_NAME" == schedule || ( "$GITHUB_EVENT_NAME" == workflow_dispatch && "${PUBLISH_NIGHTLY:-false}" == true ) ]]
    [[ "$tag" =~ ^nightly-[0-9]{8}-[0-9a-f]{8}$ && "${tag: -8}" == "${commit:0:8}" ]]
    create+=(--prerelease --target "$commit")
    publish+=(--prerelease --latest=false)
else
    [[ "$GITHUB_EVENT_NAME" == push && "$GITHUB_REF" == "refs/tags/$tag" ]]
    [[ "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]]
    publish+=(--latest)
fi

snapshot() {
    gh api --paginate --slurp "$base/releases?per_page=100" > releases.json
    latest=""
    if jq -e 'any(.[][]; .draft == false and .prerelease == false)' releases.json >/dev/null; then
        latest="$(gh api "$base/releases/latest" --jq .tag_name)"
    fi
}
verify() {
    "${notes[@]}" verify "${args[@]}" --latest "$latest"
}

# A rerun of an already published job only reads the release. In particular,
# historical tags never acquire this run's latest Nightly instead of their own.
snapshot
status="$(jq -r --arg tag "$tag" '.[][] | select(.tag_name == $tag) | .draft' releases.json)"
if [[ "$status" == false ]]; then
    verify
    exit 0
fi
[[ -z "$status" || "$status" == true ]]
"${notes[@]}" prepare "${args[@]}" --dir artifacts > pending.txt
if [[ "$tag" == nightly-* ]] && ! git show-ref --verify --quiet "refs/tags/$tag"; then
    gh api --method POST "$base/git/refs" -f ref="refs/tags/$tag" -f sha="$commit"
else
    [[ "$(git rev-parse "refs/tags/$tag^{commit}")" == "$commit" ]]
fi
if [[ -z "$status" ]]; then
    gh release create "$tag" "${create[@]}"
fi
while IFS= read -r name; do
    gh release upload "$tag" "artifacts/$name" --clobber
done < pending.txt

snapshot
gh api --method POST "$base/releases/generate-notes" -f tag_name="$tag" \
    -f target_commitish="$commit" --jq .body > changes.md
"${notes[@]}" render "${args[@]}" --latest "$latest" --dir artifacts \
    --changes changes.md --notes docs/release.md --out notes.md
gh release edit "$tag" --notes-file notes.md "${publish[@]}"
snapshot
if [[ "$tag" != nightly-* && "$tag" != "$latest" ]]; then
    echo "Stable tag did not become Latest" >&2
    exit 1
fi
verify
