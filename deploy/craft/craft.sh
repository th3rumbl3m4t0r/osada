#!/bin/bash
# The Craft apps (WordCraft, GridCraft, DeckCraft) as osada ships them: fetched at the versions in
# craft.lock, with osada's sync core and one small patch each (office/patches), built for the
# browser and for the desktop.
#
#   craft.sh bump [app=tag …]   the newest releases (or those) into craft.lock, a new PIN
#   craft.sh fits [rev]         how the patches would do on what the apps are now (or on that tag): nothing is changed
#   craft.sh fetch              the sources at craft.lock's versions, patched
#   craft.sh image              the container they are built in
#   craft.sh build app what     word|grid|deck, web|native|test|quick
#   craft.sh all                everything, one after the other (log/summary says how it went)
#   craft.sh site [plain]       out/site/craft/<PIN>/: what osada serves
#   craft.sh rpm                out/rpm: osada-craft (the native apps, for osada desktop) and osada-office (the site)
#   craft.sh diff app           the app's tree as its patch and lock file (after a change, or a conflict mended by hand)
#
# CRAFT_DIR (default /home/craft) has everything it makes. A build is kept to CRAFT_MEM and
# CRAFT_CPUS: linking an app takes some gigabytes, and a machine out of memory answers nobody.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
dir=${CRAFT_DIR:-/home/craft}
lock=$here/craft.lock
. "$lock"
image=localhost/osada-craft-build:el10

name() { case $1 in word|wordcraft) echo wordcraft;; grid|gridcraft) echo gridcraft;; deck|deckcraft) echo deckcraft;; *) echo "no app $1" >&2; exit 2;; esac; }
up() { echo "$1" | tr a-z A-Z; }

at() { # repo rev into
  [ -d "$3/.git" ] || git -c advice.detachedHead=false clone -q --filter=blob:none --no-checkout "https://github.com/storytold/$1" "$3"
  git -C "$3" cat-file -e "$2^{commit}" 2>/dev/null || git -C "$3" fetch -q origin "$2"
  git -C "$3" -c advice.detachedHead=false checkout -qf "$2"
  git -C "$3" clean -qfd
}

wire() { # app: osada's crate for it is a member of its workspace, so it is built with the same everything
  s=${1%craft}; t=$dir/src/$1
  sed -i '0,/^members = \[/s||members = ["../../office/'$s'", |' "$t/Cargo.toml"
  for c in "apps/$1-web" crates/ui-egui; do sed -i '0,/^\[dependencies\]$/s||[dependencies]\nosada-'$s' = { path = "../../../../office/'$s'" }|' "$t/$c/Cargo.toml"; done
  tag=$(up $1)_TAG; l=$root/office/patches/$1-${!tag}.lock
  if [ -s "$l" ]; then cp "$l" "$t/Cargo.lock"; fi
}

fetch() {
  local by= c
  mkdir -p "$dir"/{src,dl,log,out,cargo,target}
  for a in wordcraft gridcraft deckcraft; do
    rev=$(up $a)_REV
    at $a "${!rev}" "$dir/src/$a"
    p=$root/office/patches/$a.patch
    if [ -s "$p" ]; then
      git -C "$dir/src/$a" apply --3way --whitespace=nowarn "$p" 2>/dev/null || {
        c=$(git -C "$dir/src/$a" diff --name-only --diff-filter=U | sed "s|^|  $dir/src/$a/|")
        # (nothing in conflict: a file is gone there, and then none of the patch is in)
        [ -n "$c" ] || git -C "$dir/src/$a" apply --3way --whitespace=nowarn "$p"
        by=$by$'\n'$c; }
      git -C "$dir/src/$a" reset -q
    fi
    wire $a
    # the translations go with the app's version; it names them where they are not in its own source
    if [ -s "$dir/src/$a/craft-i18n.rev" ]; then at craft-i18n "$(tr -d ' \n' < "$dir/src/$a/craft-i18n.rev")" "$dir/src/craft-i18n-$a"; fi
  done
  at craft-fonts "$FONTS_REV" "$dir/src/craft-fonts"
  rm -rf "$dir/office"; cp -r "$root/office" "$dir/office"
  if [ ! -x "$dir/binaryen/bin/wasm-opt" ] || [ "$(cat "$dir/binaryen/.version" 2>/dev/null)" != "$BINARYEN" ]; then
    t=$dir/dl/binaryen-$BINARYEN.tgz
    curl -fsSL -o "$t" "https://github.com/WebAssembly/binaryen/releases/download/$BINARYEN/binaryen-$BINARYEN-x86_64-linux.tar.gz"
    echo "$BINARYEN_SHA256  $t" | sha256sum -c --quiet
    rm -rf "$dir/binaryen"; mkdir "$dir/binaryen"; tar xzf "$t" -C "$dir/binaryen" --strip-components=1; echo "$BINARYEN" > "$dir/binaryen/.version"
  fi
  [ -z "$by" ] || { echo "to mend by hand (<<<<<<<), then craft.sh diff <app>:$by" >&2; return 1; }
}

inside() {
  # </dev/null: podman would take the caller's stdin
  podman run --rm --init --memory "${CRAFT_MEM:-9g}" --memory-swap "${CRAFT_MEM:-9g}" --cpus "${CRAFT_CPUS:-3}" --cpu-shares 200 --pids-limit 4000 \
    -v "$dir:/c:z" -w /c -e CARGO_HOME=/c/cargo -e CARGO_TERM_COLOR=never -e ROUNDS -e SEED -e CORPUS -e ONLY -e RUST_TEST_THREADS -e CARGO_BUILD_JOBS="${CRAFT_JOBS:-3}" "$image" bash -euo pipefail -c "$1" </dev/null
}

build() {
  local a what env; a=$(name "$1"); what=$2
  env="export CRAFT_PIN=$PIN CARGO_TARGET_DIR=/c/target/$a-$what CRAFT_I18N_DIR=/c/src/craft-i18n-$a CRAFT_FONTS_DIR=/c/src/craft-fonts PATH=/c/cargo/bin:/c/binaryen/bin:\$PATH; cd /c/src/$a"
  case $what in
    native) inside "$env; cargo build --release -p $a -p $a-cli; mkdir -p /c/out/native; install -s \$CARGO_TARGET_DIR/release/$a \$CARGO_TARGET_DIR/release/$a-cli /c/out/native/; ls -la /c/out/native" ;;
    web)
      inside "$env; [ \"\$(wasm-bindgen --version 2>/dev/null)\" = 'wasm-bindgen $WASM_BINDGEN' ] || cargo install --locked --force wasm-bindgen-cli --version $WASM_BINDGEN --target-dir /c/target/bindgen
        # the browser has the pages' fonts; the big ones come when a document wants them
        unset CRAFT_FONTS_DIR
        # small rather than fast: WordCraft is 150 MB of code at opt-level 3
        export CARGO_PROFILE_RELEASE_OPT_LEVEL=s CARGO_PROFILE_RELEASE_STRIP=symbols
        cargo build --release -p $a-web --target wasm32-unknown-unknown
        o=/c/out/web/$a; rm -rf \$o; mkdir -p \$o
        wasm-bindgen --target web --no-typescript --weak-refs --out-dir \$o --out-name $a \$CARGO_TARGET_DIR/wasm32-unknown-unknown/release/$a-web.wasm
        wasm-opt -Oz --all-features -o \$o/x.wasm \$o/${a}_bg.wasm; mv \$o/x.wasm \$o/${a}_bg.wasm
        ls -la \$o" ;;
    test) inside "$env; export CARGO_TARGET_DIR=/c/target/$a-test CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_OPT_LEVEL=1 BLANK=/c/out/blank; mkdir -p \$BLANK; cd /c/office/sync; cargo test --release; cd ../testing; cargo test --release; cd /c/src/$a; cargo test --release -p osada-$1 ${CRAFT_TEST:-} -- --nocapture ${CRAFT_FILTER:-}" ;;
    # the program in a hurry, for trying it: out/quick (slow and big; not for shipping)
    quick) inside "$env; export CARGO_TARGET_DIR=/c/target/$a-test CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_OPT_LEVEL=1; cargo build --release -p $a; mkdir -p /c/out/quick/$PIN; install -s \$CARGO_TARGET_DIR/release/$a /c/out/quick/$PIN/; ls -la /c/out/quick/$PIN" ;;
    *) echo "web, native, test or quick" >&2; exit 2 ;;
  esac
}

site() {
  o=$dir/out/site/craft/$PIN; rm -rf "$dir/out/site"; mkdir -p "$o"
  for a in wordcraft gridcraft deckcraft; do mkdir "$o/$a"; cp -r "$dir/out/web/$a"/* "$o/$a/"; done
  # an empty file of each, for "new…" (made by the apps' tests: out/blank)
  cp "$root/office/blank/blank.docx" "$o/wordcraft/"; cp "$root/office/blank/blank.xlsx" "$o/gridcraft/"; cp "$root/office/blank/blank.pptx" "$o/deckcraft/"
  { echo "pin=$PIN"; grep -E '_(TAG|REV)=' "$lock"; } > "$o/VERSIONS"
  # small on the way, made once: osada sends them as they are (craft.sh site plain: not for tests)
  [ "${1:-}" = plain ] || inside "cd /c/out/site/craft/$PIN; find . -name '*.wasm' -o -name '*.js' | xargs -P3 -I{} sh -c 'brotli -kq 11 --lgwin=24 {}; gzip -k9n {}'"
  du -sh "$o"/*
}

rpm() { # after `all` and `site`: made here, signed where the key is (packaging/extra-to-site.sh)
  local n=osada-craft-$PIN w=$dir/rpm a ap; rm -rf "$w"; mkdir -p "$w/$n"/{native,desktop,licenses,craft} "$w"/{SOURCES,SPECS,BUILD,RPMS,SRPMS} "$dir/out/rpm"
  [ -d "$dir/out/site/craft/$PIN" ] && ls "$dir/out/site/craft/$PIN"/*/*.wasm.br >/dev/null || { echo "craft.sh site first (not plain)" >&2; exit 1; }
  cp -r "$dir/out/site/craft/$PIN" "$w/$n/craft/"
  for a in wordcraft gridcraft deckcraft; do
    cp "$dir/out/native/$a" "$w/$n/native/"
    ap=io.github.th3rumbl3m4t0r.osada.$a
    cp "$dir/src/$a/assets/app-icon/hicolor/scalable/apps/ai.storyteller.$a.svg" "$w/$n/desktop/$ap.svg"
    # what a desktop calls their windows; they are started by osada desktop, so in no menu
    printf '[Desktop Entry]\nType=Application\nName=%s (osada)\nExec=osada-desktop\nIcon=%s\nStartupWMClass=%s\nNoDisplay=true\nTerminal=false\n' "$(sed -n 's/^Name=//p' "$dir/src/$a/packaging/linux/ai.storyteller.$a.desktop" | head -1)" $ap $ap > "$w/$n/desktop/$ap.desktop"
    for f in LICENSE-MIT LICENSE-APACHE NOTICE ATTRIBUTION.md; do [ -f "$dir/src/$a/$f" ] && cp "$dir/src/$a/$f" "$w/$n/licenses/$a-$f"; done
  done
  cp "$root/LICENSE" "$w/$n/licenses/osada-LICENSE" 2>/dev/null || true
  tar -C "$w" -cf "$w/SOURCES/$n.tar" "$n"; rm -rf "${w:?}/$n"
  cp "$root/packaging/rpm/osada-craft.spec" "$w/SPECS/"
  podman run --rm -v "$dir:/c:z" -w /c/rpm "${CRAFT_RPM_IMAGE:-localhost/osada-gtk-build:el10}" rpmbuild -bb --define "_topdir /c/rpm" --define "pin $PIN" --define "_binary_payload w19T0.zstdio" \
    --define "tags WordCraft $WORDCRAFT_TAG, GridCraft $GRIDCRAFT_TAG, DeckCraft $DECKCRAFT_TAG" --define "osada $(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)" SPECS/osada-craft.spec </dev/null
  mv "$w"/RPMS/*/*.rpm "$dir/out/rpm/"; rm -rf "$w"; ls -la "$dir/out/rpm"
}

fits() { # after fetch
  local a t p f
  for a in wordcraft gridcraft deckcraft; do
    git -C "$dir/src/$a" fetch -q origin "${1:-HEAD}"; t=$dir/fits/$a; p=$root/office/patches/$a.patch
    rm -rf "$t"; git -C "$dir/src/$a" worktree prune
    git -C "$dir/src/$a" -c advice.detachedHead=false worktree add -q --detach "$t" FETCH_HEAD
    # file by file: one that is gone there does not hide the others
    f=$(grep -c '^diff --git' "$p"); echo "$a $(git -C "$t" log -1 --format='%h %cs'): $f files in the patch"
    sed -n 's|^diff --git a/.* b/||p' "$p" | while read -r x; do
      git -C "$t" apply --3way --whitespace=nowarn --include="$x" "$p" >/dev/null 2>&1 || echo "  by hand: $x"; done
    git -C "$dir/src/$a" worktree remove --force "$t"
  done
  rm -rf "$dir/fits"
}

bump() {
  new=$lock.new; cp "$lock" "$new"
  for a in wordcraft gridcraft deckcraft; do
    tag=
    for x in "$@"; do [ "$(name "${x%%=*}")" = $a ] && tag=${x#*=}; done
    refs=$(git ls-remote --tags --refs "https://github.com/storytold/$a" | awk '{sub("refs/tags/","",$2); print $2, $1}')
    [ -n "$tag" ] || { [ $# -gt 0 ] && continue; tag=$(echo "$refs" | grep -E '^v[0-9]+\.[0-9]+\.[0-9]+ ' | sort -V | tail -1 | cut -d' ' -f1); }
    rev=$(git ls-remote "https://github.com/storytold/$a" "refs/tags/$tag^{}" "refs/tags/$tag" | sort -k2 -r | head -1 | cut -f1)
    [ -n "$rev" ] || { echo "$a has no $tag" >&2; exit 1; }
    sed -i "s|^$(up $a)_TAG=.*|$(up $a)_TAG=$tag|; s|^$(up $a)_REV=.*|$(up $a)_REV=$rev|" "$new"
    echo "$a $tag $rev"
  done
  cmp -s "$lock" "$new" && { rm "$new"; echo "nothing newer"; return; }
  sed -i "s/^PIN=.*/PIN=$((PIN + 1))/" "$new"; mv "$new" "$lock"
  echo "now: craft.sh fetch (it names what to mend by hand), craft.sh all, tests/office/run.sh"
}

case ${1:-} in
  bump) shift; bump "$@" ;;
  fits) fits "${2:-}" ;;
  fetch) fetch ;;
  image) podman build -q -t "$image" -f "$here/Containerfile" "$here" ;;
  build) build "$2" "$3" ;;
  all) mkdir -p "$dir/log"; : > "$dir/log/summary"
    for a in word grid deck; do for w in web native; do s=$(date +%s); r=0; build $a $w > "$dir/log/$a-$w.log" 2>&1 || r=$?; echo "$a $w exit $r $(( $(date +%s) - s ))s" >> "$dir/log/summary"; done; done
    cat "$dir/log/summary"; ! grep -vq 'exit 0' "$dir/log/summary" ;;
  site) site "${2:-}" ;;
  rpm) rpm ;;
  diff) a=$(name "$2"); tag=$(up $a)_TAG; cd "$dir/src/$a"; git add -AN
    git diff -- . ':!*Cargo.toml' ':!Cargo.lock' > "$root/office/patches/$a.patch"; git reset -q
    rm -f "$root/office/patches/$a"-*.lock; cp Cargo.lock "$root/office/patches/$a-${!tag}.lock"; diffstat=$(git diff --stat); echo "$diffstat" ;;
  *) sed -n '2,21p' "$0"; exit 2 ;;
esac
