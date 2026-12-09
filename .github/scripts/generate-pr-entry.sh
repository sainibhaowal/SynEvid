#!/usr/bin/env bash
# Generate PR changelog entry from PR metadata
# Called during PR CI to create CHANGELOG/ENTRIES/PR-<number>.md
# Production-grade: used by Release Drafter, Release Please, Changesets

# Don't fail on errors - we want to always generate an entry
set +e

PR_NUMBER="${PR_NUMBER:-${1:-}}"
PR_TITLE="${PR_TITLE:-${2:-}}"
PR_BODY="${PR_BODY:-${3:-}}"
PR_AUTHOR="${PR_AUTHOR:-${4:-}}"
BASE_SHA="${BASE_SHA:-${5:-}}"
HEAD_SHA="${HEAD_SHA:-${6:-}}"

if [[ -z "$PR_NUMBER" ]]; then
  # Try to get from GitHub context
  PR_NUMBER="${GITHUB_EVENT_PULL_REQUEST_NUMBER:-}"
fi

if [[ -z "$PR_NUMBER" ]]; then
  echo "Error: PR_NUMBER not set"
  exit 1
fi

ENTRY_DIR="CHANGELOG/ENTRIES"
ENTRY_FILE="${ENTRY_DIR}/PR-${PR_NUMBER}.md"

mkdir -p "$ENTRY_DIR"

# Get commit list for this PR - handle case where BASE_SHA or HEAD_SHA might be invalid
COMMITS=""
if [[ -n "$BASE_SHA" && -n "$HEAD_SHA" ]]; then
  # Use git merge-base to check if the range is valid first
  # --is-ancestor returns 0 if BASE_SHA is ancestor of HEAD_SHA, 1 if not, 128 on error
  if git merge-base --is-ancestor "$BASE_SHA" "$HEAD_SHA" 2>/dev/null; then
    COMMITS=$(git log --oneline --no-merges "${BASE_SHA}..${HEAD_SHA}" 2>/dev/null | head -50 || echo "")
  elif [[ $? -eq 1 ]]; then
    # Not an ancestor, but command succeeded - just no commits in range
    COMMITS=""
  else
    # Error (exit code 128) - treat as empty
    COMMITS=""
  fi
fi

# Categorize commits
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
done <<< "$COMMITS"

# Determine PR type from labels or title
PR_TYPE="Changed"
if [[ "$PR_TITLE" =~ ^feat ]] || [[ "${#FEATURES[@]}" -gt 0 ]]; then
  PR_TYPE="Added"
elif [[ "$PR_TITLE" =~ ^fix ]] || [[ "${#FIXES[@]}" -gt 0 ]]; then
  PR_TYPE="Fixed"
elif [[ "$PR_TITLE" =~ ^doc ]] || [[ "${#DOCS[@]}" -gt 0 ]]; then
  PR_TYPE="Documentation"
elif [[ "$PR_TITLE" =~ ^refactor ]]; then
  PR_TYPE="Refactored"
elif [[ "$PR_TITLE" =~ ^test ]]; then
  PR_TYPE="Tests"
elif [[ "$PR_TITLE" =~ ^chore ]] || [[ "$PR_TITLE" =~ ^ci ]]; then
  PR_TYPE="Chore"
fi

# Check for breaking changes
HAS_BREAKING=false
if [[ "${#BREAKING[@]}" -gt 0 ]]; then
  HAS_BREAKING=true
fi

# Write entry file
mkdir -p "$ENTRY_DIR"

# Use a temp file for PR body to avoid heredoc issues
PR_BODY_FILE=$(mktemp)
printf '%s\n' "$PR_BODY" > "$PR_BODY_FILE"

{
  echo "---"
  echo "pr_number: ${PR_NUMBER}"
  echo "pr_title: \"${PR_TITLE}\""
  echo "pr_type: \"${PR_TYPE}\""
  echo "pr_author: \"${PR_AUTHOR}\""
  echo "merged_at: \"$(date -u +"%Y-%m-%dT%H:%M:%SZ" 2>/dev/null || date -u +"%Y-%m-%dT%H:%M:%SZ")\""
  echo "base_sha: \"${BASE_SHA}\""
  echo "head_sha: \"${HEAD_SHA}\""
  echo "has_breaking: ${HAS_BREAKING}"
  echo "---"
  echo ""
  echo "# PR #${PR_NUMBER}: ${PR_TITLE}"
  echo ""
  echo "**Author:** @${PR_AUTHOR}"
  echo "**Type:** ${PR_TYPE}"
  echo "**Merged:** $(date -u +"%Y-%m-%d" 2>/dev/null || date -u +"%Y-%m-%d")"
  echo "**Commits:** $(echo "$COMMITS" | grep -c '^' || echo 0)"
  echo ""
  cat "$PR_BODY_FILE"
  echo ""
  echo "## Changes"
  echo ""
} > "$ENTRY_FILE"

# Write categorized changes
write_category() {
  local name="$1"
  shift
  local arr=("$@")
  if [[ "${#arr[@]}" -gt 0 ]]; then
    echo "### ${name}" >> "$ENTRY_FILE"
    printf '%s\n' "${arr[@]}" >> "$ENTRY_FILE"
    echo "" >> "$ENTRY_FILE"
  fi
}

write_category "Breaking Changes" "${BREAKING[@]}"
write_category "Features" "${FEATURES[@]}"
write_category "Bug Fixes" "${FIXES[@]}"
write_category "Improvements" "${CHANGES[@]}"
write_category "Refactoring" "${REFACTORS[@]}"
write_category "Documentation" "${DOCS[@]}"
write_category "Tests" "${TESTS[@]}"
write_category "Chores & Maintenance" "${CHORES[@]}"
write_category "Security" "${SECURITY[@]}"

# Add commit list
echo "## Commits" >> "$ENTRY_FILE"
echo "" >> "$ENTRY_FILE"
echo "$COMMITS" | while IFS= read -r line; do
  [[ -n "$line" ]] && echo "- $line" >> "$ENTRY_FILE"
done

# Clean up
rm -f "$PR_BODY_FILE"

echo "Created PR entry: $ENTRY_FILE"
exit 0