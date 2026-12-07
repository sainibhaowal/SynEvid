#!/usr/bin/env bash
# Generate version changelog from tag (NO RELEASE - just CHANGELOG/versions/vX.Y.Z.md)
# Called on tag push (manual) or after semantic-release

set -euo pipefail

TAG_NAME="${TAG_NAME:-${1:-}}"
if [[ -z "$TAG_NAME" ]]; then
  echo "Error: TAG_NAME not set"
  exit 1
fi

VERSION="${TAG_NAME#v}"
OUTPUT_DIR="CHANGELOG/versions"
OUTPUT_FILE="${OUTPUT_DIR}/${TAG_NAME}.md"
PREVIOUS_TAG=$(git tag --sort=-version:refname | grep -E '^v[0-9]+\.[0-9]+\.[0-9]+$' | grep -A1 "^${TAG_NAME}$" | tail -1 || echo "")

mkdir -p "$OUTPUT_DIR"

# Get commit range
if [[ -n "$PREVIOUS_TAG" ]]; then
  RANGE="${PREVIOUS_TAG}..${TAG_NAME}"
else
  RANGE="${TAG_NAME}"
fi

# Get all commits in range
ALL_COMMITS=$(git log --oneline --no-merges "$RANGE" 2>/dev/null || echo "")
COMMIT_COUNT=$(echo "$ALL_COMMITS" | grep -c '^' || echo 0)

# Categorize all commits in range
FEATURES=()
FIXES=()
CHANGES=()
DOCS=()
REFACTORS=()
TESTS=()
CHORES=()
BREAKING=()
SECURITY=()

while IFS= read -r commit; do
  [[ -z "$commit" ]] && continue
  msg=$(git log -1 --format="%s" "$commit" 2>/dev/null)
  hash=$(git log -1 --format="%h" "$commit" 2>/dev/null)
  body=$(git log -1 --format="%b" "$commit" 2>/dev/null)
  
  # Check for breaking change in body
  if echo "$body" | grep -qi "BREAKING CHANGE"; then
    BREAKING+=("- ${msg} (${hash})")
    continue
  fi
  
  case "$msg" in
    feat*|"feature"*) FEATURES+=("- ${msg} (${hash})") ;;
    fix*|"bug"*) FIXES+=("- ${msg} (${hash})") ;;
    "perf"*) CHANGES+=("- ${msg} (${hash})") ;;
    "docs"*|"doc:"*) DOCS+=("- ${msg} (${hash})") ;;
    "refactor"*|"refact"*) REFACTORS+=("- ${msg} (${hash})") ;;
    "test"*|"tests"*) TESTS+=("- ${msg} (${hash})") ;;
    "chore"*|"build"*|"ci"*|"ci("*) CHORES+=("- ${msg} (${hash})") ;;
    "security"*|"sec:"*) SECURITY+=("- ${msg} (${hash})") ;;
    "BREAKING"*|"!"*) BREAKING+=("- ${msg} (${hash})") ;;
    *) CHANGES+=("- ${msg} (${hash})") ;;
  esac
done <<< "$ALL_COMMITS"

# Build version changelog
OUTPUT_DIR="CHANGELOG/versions"
OUTPUT_FILE="${OUTPUT_DIR}/${TAG_NAME}.md"

mkdir -p "$OUTPUT_DIR"

cat > "$OUTPUT_FILE" <<EOF
# Changelog - ${TAG_NAME} ($(date -u +"%Y-%m-%d"))

SynEvid ${TAG_NAME} — Release ${VERSION}

## Highlights

EOF

# Add highlight summary
HIGHLIGHTS=()
[[ "${#FEATURES[@]}" -gt 0 ]] && HIGHLIGHTS+=("${#FEATURES[@]} features")
[[ "${#FIXES[@]}" -gt 0 ]] && HIGHLIGHTS+=("${#FIXES[@]} fixes")
[[ "${#BREAKING[@]}" -gt 0 ]] && HIGHLIGHTS+=("${#BREAKING[@]} breaking changes")
[[ "${#SECURITY[@]}" -gt 0 ]] && HIGHLIGHTS+=("${#SECURITY[@]} security improvements")
[[ "${#CHANGES[@]}" -gt 0 || "${#REFACTORS[@]}" -gt 0 || "${#TESTS[@]}" -gt 0 ]] && HIGHLIGHTS+=("$((${#CHANGES[@]} + ${#REFACTORS[@]} + ${#TESTS[@]})) other improvements")

if [[ "${#HIGHLIGHTS[@]}" -gt 0 ]]; then
  IFS=', '
  echo "- ${HIGHLIGHTS[*]}" >> "$OUTPUT_FILE"
fi

echo "" >> "$OUTPUT_FILE"

# Write detailed sections
write_section() {
  local title="$1"
  shift
  local arr=("$@")
  if [[ "${#arr[@]}" -gt 0 ]]; then
    echo "## ${title}" >> "$OUTPUT_FILE"
    printf '%s\n' "${arr[@]}" >> "$OUTPUT_FILE"
    echo "" >> "$OUTPUT_FILE"
  fi
}

write_section "Breaking Changes" "${BREAKING[@]}"
write_section "Security" "${SECURITY[@]}"
write_section "Features" "${FEATURES[@]}"
write_section "Bug Fixes" "${FIXES[@]}"
write_section "Improvements" "${CHANGES[@]}"
write_section "Refactoring" "${REFACTORS[@]}"
write_section "Documentation" "${DOCS[@]}"
write_section "Tests" "${TESTS[@]}"
write_section "Chores & Maintenance" "${CHORES[@]}"
write_section "Security" "${SECURITY[@]}"

# Add PR metadata from both ARCHIVE (merged) and ENTRIES (unmerged/open PRs)
PR_METADATA_DIRS=("CHANGELOG/ARCHIVE" "CHANGELOG/ENTRIES")
PR_FOUND=false

for ARCHIVE_DIR in "${PR_METADATA_DIRS[@]}"; do
  if [[ -d "$ARCHIVE_DIR" ]]; then
    for entry in "$ARCHIVE_DIR"/*.md; do
      [[ -f "$entry" ]] || continue
      pr_num=$(grep '^pr_number:' "$entry" 2>/dev/null | cut -d' ' -f2)
      pr_type=$(grep '^pr_type:' "$entry" 2>/dev/null | cut -d' ' -f2- | tr -d '"')
      pr_title=$(grep '^pr_title:' "$entry" 2>/dev/null | cut -d' ' -f2- | tr -d '"')
      pr_author=$(grep '^pr_author:' "$entry" 2>/dev/null | cut -d' ' -f2)
      merged_at=$(grep '^merged_at:' "$entry" 2>/dev/null | cut -d' ' -f2- | tr -d '"')
      
      if [[ -n "$pr_num" ]]; then
        if [[ "$PR_FOUND" == "false" ]]; then
          echo "## Pull Requests" >> "$OUTPUT_FILE"
          echo "" >> "$OUTPUT_FILE"
          PR_FOUND=true
        fi
        status="merged"
        if [[ "$ARCHIVE_DIR" == "CHANGELOG/ENTRIES" ]]; then
          status="open (included in this release)"
        fi
        echo "- **PR #${pr_num}** (${pr_type}): ${pr_title} (@${pr_author}) — ${merged_at} [${status}]" >> "$OUTPUT_FILE"
      fi
    done
  fi
done

if [[ "$PR_FOUND" == "true" ]]; then
  echo "" >> "$OUTPUT_FILE"
fi

# Add commit list
echo "## All Commits (${COMMIT_COUNT})" >> "$OUTPUT_FILE"
echo "" >> "$OUTPUT_FILE"
echo "$ALL_COMMITS" | while IFS= read -r line; do
  [[ -n "$line" ]] && echo "- $line" >> "$OUTPUT_FILE"
done

# Add metadata
cat >> "$OUTPUT_FILE" <<EOF

---

**Release Metadata:**
- **Version:** ${VERSION}
- **Tag:** ${TAG_NAME}
- **Date:** $(date -u +"%Y-%m-%d")
- **Commit Count:** ${COMMIT_COUNT}
- **Previous Tag:** ${PREVIOUS_TAG:-"(initial release)"}
- **Generated:** $(date -u +"%Y-%m-%dT%H:%M:%SZ")

**Verification:**
- SHA256: \$(git rev-parse ${TAG_NAME})
- Signed: \$(git tag -v ${TAG_NAME} 2>&1 | head -1)
EOF

echo "Generated version changelog: $OUTPUT_FILE"