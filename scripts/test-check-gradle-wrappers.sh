#!/usr/bin/env bash
# Exercise scripts/check-gradle-wrappers.sh in a fixture Git checkout whose curl on PATH answers
# services.gradle.org from fixed checksums, so each case asserts the exact verdict offline.
set -euo pipefail
# The fixtures' findings are not the job's: none of them goes into its reports.
unset KRUSTY_TEST_REPORTS

# Hooks export repository-local settings that override even `git -C`. Never let fixture commands
# inherit the calling repository's object store, worktree, or index.
while IFS= read -r variable; do
  unset "$variable"
done < <(git rev-parse --local-env-vars)

repo=$(cd "$(dirname "$0")/.." && pwd)
fixture=$(mktemp -d)
trap 'rm -rf "$fixture"' EXIT
tree=$fixture/tree
mkdir -p "$tree/scripts" "$fixture/bin"
cp "$repo/scripts/check-gradle-wrappers.sh" "$tree/scripts/"
git init -q "$tree"

printf 'wrapper jar\n' > "$fixture/wrapper.jar"
jar_sum=$(sha256sum "$fixture/wrapper.jar" | cut -d' ' -f1)
zip_sum=1111111111111111111111111111111111111111111111111111111111111111
cat > "$fixture/bin/curl" <<CURL
#!/usr/bin/env bash
echo "\${@: -1}" >> "$fixture/curls"
case "\${@: -1}" in
  https://services.gradle.org/distributions/gradle-8.14.3-wrapper.jar.sha256) echo $jar_sum ;;
  https://services.gradle.org/distributions/gradle-8.14.3-bin.zip.sha256) echo $zip_sum ;;
  *) echo "unexpected curl call: \$*" >&2; exit 22 ;;
esac
CURL
chmod +x "$fixture/bin/curl"

# One wrapper at $1, from the fixture jar, with the given distributionUrl and distributionSha256Sum.
wrapper() {
  local dir=$tree/$1/gradle/wrapper
  mkdir -p "$dir"
  cp "$fixture/wrapper.jar" "$dir/gradle-wrapper.jar"
  {
    echo 'distributionBase=GRADLE_USER_HOME'
    echo "distributionSha256Sum=$3"
    echo "distributionUrl=$2"
  } > "$dir/gradle-wrapper.properties"
  git -C "$tree" add "$1"
}
good_url='https\://services.gradle.org/distributions/gradle-8.14.3-bin.zip'

pins=$tree/scripts/gradle-wrapper.sha256
# The pin file, with the given wrapper jar and distribution checksums.
pin() {
  printf '%s  gradle-8.14.3-wrapper.jar\n%s  gradle-8.14.3-bin.zip\n' "$1" "$2" > "$pins"
}
pin "$jar_sum" "$zip_sum"
commit() {
  git -C "$tree" add -A
  git -C "$tree" -c user.name=fixture -c user.email=fixture@example.invalid -c commit.gpgsign=false \
    commit -q --no-verify --allow-empty -m "$1"
}

failures=0
run_case() {
  local name=$1 status=$2 stderr=$3 actual_status=0
  : > "$fixture/curls"
  PATH="$fixture/bin:$PATH" "$tree/scripts/check-gradle-wrappers.sh" "${@:4}" \
    > "$fixture/out" 2> "$fixture/err" || actual_status=$?
  if [[ $actual_status != "$status" || -s "$fixture/out" || $(cat "$fixture/err") != "$stderr" ]]; then
    echo "$name: expected status $status and stderr:" >&2
    printf '%s\n' "$stderr" >&2
    echo "got status $actual_status, stdout:" >&2
    cat "$fixture/out" >&2
    echo "stderr:" >&2
    cat "$fixture/err" >&2
    failures=$((failures + 1))
  fi
}

run_case 'no wrapper' 1 'no committed gradle-wrapper.jar'

wrapper a "$good_url" "$zip_sum"
wrapper b "$good_url" "$zip_sum"
run_case 'published wrappers' 0 ''

echo tampered >> "$tree/b/gradle/wrapper/gradle-wrapper.jar"
tampered=$(sha256sum "$tree/b/gradle/wrapper/gradle-wrapper.jar" | cut -d' ' -f1)
run_case 'tampered jar' 1 \
  "b/gradle/wrapper/gradle-wrapper.jar: SHA-256 $tampered is not Gradle 8.14.3's wrapper jar ($jar_sum)"

wrapper b "$good_url" 2222222222222222222222222222222222222222222222222222222222222222
run_case 'wrong distribution checksum' 1 \
  "b/gradle/wrapper/gradle-wrapper.properties: distributionSha256Sum '2222222222222222222222222222222222222222222222222222222222222222' is not gradle-8.14.3-bin.zip's SHA-256 ($zip_sum)"

wrapper b "$good_url" ''
run_case 'unpinned distribution' 1 \
  "b/gradle/wrapper/gradle-wrapper.properties: distributionSha256Sum '' is not gradle-8.14.3-bin.zip's SHA-256 ($zip_sum)"

wrapper b 'https\://example.com/gradle-8.14.3-bin.zip' "$zip_sum"
run_case 'foreign distribution' 1 \
  'b/gradle/wrapper/gradle-wrapper.properties: distributionUrl is not a services.gradle.org distribution: https://example.com/gradle-8.14.3-bin.zip'

wrapper b "$good_url" "$zip_sum"
rm "$tree/b/gradle/wrapper/gradle-wrapper.properties"
run_case 'wrapper without properties' 1 \
  'b/gradle/wrapper/gradle-wrapper.jar: not a wrapper jar beside its gradle-wrapper.properties'

# Fail unless the last case downloaded exactly these files' checksums.
downloaded() {
  local name=$1 expected actual
  shift
  expected=$(for file; do echo "https://services.gradle.org/distributions/$file.sha256"; done)
  actual=$(cat "$fixture/curls")
  if [[ $actual != "$expected" ]]; then
    printf '%s: expected downloads:\n%s\ngot:\n%s\n' "$name" "$expected" "$actual" >&2
    failures=$((failures + 1))
  fi
}

wrapper b "$good_url" "$zip_sum"
git -C "$tree" add scripts
run_case 'no base' 0 ''
downloaded 'no base' gradle-8.14.3-wrapper.jar gradle-8.14.3-bin.zip

commit base
base=$(git -C "$tree" rev-parse HEAD)
run_case 'base is HEAD' 0 '' "$base"
downloaded 'base is HEAD' gradle-8.14.3-wrapper.jar gradle-8.14.3-bin.zip

commit change
run_case 'unchanged pins' 0 '' "$base"
downloaded 'unchanged pins'

# A jar and its pin changed together: the new row is checked against the published checksum.
echo tampered >> "$tree/a/gradle/wrapper/gradle-wrapper.jar"
cp "$tree/a/gradle/wrapper/gradle-wrapper.jar" "$tree/b/gradle/wrapper/gradle-wrapper.jar"
tampered=$(sha256sum "$tree/a/gradle/wrapper/gradle-wrapper.jar" | cut -d' ' -f1)
pin "$tampered" "$zip_sum"
commit repin
run_case 'repinned jar' 1 \
  "scripts/gradle-wrapper.sha256: $tampered is not gradle-8.14.3-wrapper.jar's published SHA-256 ($jar_sum)" "$base"
downloaded 'repinned jar' gradle-8.14.3-wrapper.jar

# A changed jar whose pin did not change fails without any download.
pin "$jar_sum" "$zip_sum"
run_case 'jar differs from its pin' 1 \
  "a/gradle/wrapper/gradle-wrapper.jar: SHA-256 $tampered is not Gradle 8.14.3's wrapper jar ($jar_sum)
b/gradle/wrapper/gradle-wrapper.jar: SHA-256 $tampered is not Gradle 8.14.3's wrapper jar ($jar_sum)" "$base"
downloaded 'jar differs from its pin'

wrapper a "$good_url" "$zip_sum"
wrapper b "$good_url" "$zip_sum"
printf '%s  gradle-8.14.3-wrapper.jar\n' "$jar_sum" > "$pins"
run_case 'unpinned version' 1 \
  "scripts/gradle-wrapper.sha256: no row for gradle-8.14.3-bin.zip, which a/gradle/wrapper/gradle-wrapper.properties needs
scripts/gradle-wrapper.sha256: no row for gradle-8.14.3-bin.zip, which b/gradle/wrapper/gradle-wrapper.properties needs" "$base"

pin "$jar_sum" "$zip_sum"
echo "$jar_sum  gradle-8.14.3-wrapper.jar" >> "$pins"
run_case 'pinned twice' 1 'scripts/gradle-wrapper.sha256: gradle-8.14.3-wrapper.jar is pinned twice' "$base"

echo 'not a row' > "$pins"
run_case 'malformed row' 1 "scripts/gradle-wrapper.sha256: not a '<sha256>  <gradle file>' row: not a row" "$base"

pin "$jar_sum" "$zip_sum"
run_case 'unknown base' 2 'unknown base revision: nowhere' nowhere

if ((failures)); then
  exit 1
fi
echo "check-gradle-wrappers: all cases passed"
