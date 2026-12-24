#!/bin/sh
# Builds the Linux programs in containers, then the .deb and the .rpm.
# Usage: build.sh [version]
# Needs Docker, the Rust toolchain of the machine, and ui/dist (pnpm build).
# `cargo xtask bundle-app` calls it. Everything ends up in dist/linux.
set -eu

here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
root=$(CDPATH= cd -- "$here/../.." && pwd)
version="${1:-0.0.0}"
out="$root/dist/linux"
cd "$root"
cargo_home="${CARGO_HOME:-$HOME/.cargo}"
rustup_home="${RUSTUP_HOME:-$HOME/.rustup}"

[ -f "$root/ui/dist/index.html" ] || {
  echo "ui/dist is missing: run pnpm build in ui/" >&2
  exit 1
}
for system in el8 webkit41; do
  docker build -q --target "$system" -t "banc-linux-build:$system" "$here" >/dev/null
done

# run <system> <command...>: as this user, in the repository.
run() {
  system=$1
  shift
  docker run --rm --user "$(id -u):$(id -g)" --network host \
    -v "$root:$root" -v "$cargo_home:$cargo_home" -v "$rustup_home:$rustup_home:ro" \
    -e HOME=/tmp -e CARGO_HOME="$cargo_home" -e RUSTUP_HOME="$rustup_home" \
    -e PATH="$cargo_home/bin:/usr/local/bin:/usr/bin:/bin" \
    -e RUSTUP_TOOLCHAIN -e CARGO_BUILD_JOBS -e CARGO_INCREMENTAL=0 \
    -e BANC_VERSION="$version" -e BANC_RELEASE_PUBLIC_KEY -e BANC_UPDATE_SITE -e BANC_UPDATE_CHECK_SECS \
    -e TAURI_CONFIG="{\"version\":\"$version\"}" \
    -w "$root" "banc-linux-build:$system" "$@"
}

# assemble <version> <folder of the programs> <destination>
assemble() {
  files="$out/files-$1"
  rm -rf "$files"
  mkdir -p "$3" "$files/opt/banc/package" "$files/usr/lib/systemd/system" \
    "$files/usr/share/applications" "$files/etc/xdg/autostart"
  cp -p "$2"/* "$files/opt/banc/package/"
  cp "$here/banc-agent.service" "$files/usr/lib/systemd/system/"
  cp "$here/com.banc.app.desktop" "$files/usr/share/applications/"
  cp "$here/com.banc.session.desktop" "$files/etc/xdg/autostart/"
  for icon in 32x32:32x32 128x128:128x128 256x256:128x128@2x 512x512:icon; do
    dir="$files/usr/share/icons/hicolor/${icon%%:*}/apps"
    mkdir -p "$dir"
    cp "$root/ui/src-tauri/icons/${icon#*:}.png" "$dir/com.banc.app.png"
  done
  # Whatever the umask of the machine that builds is.
  find "$files" -type d -exec chmod 755 {} +
  find "$files" -type f -exec chmod 644 {} +
  chmod 755 "$files/opt/banc/package"/*

  run el8 rpmbuild -bb --quiet --define "_topdir $out/rpmbuild-$1" --define "_rpmdir $3" \
    --define "_rpmfilename %%{NAME}-%%{VERSION}-%%{RELEASE}.%%{ARCH}.rpm" \
    --define "banc_version $1" --define "banc_files $files" "$here/rpm/banc.spec"

  size=$(du -sk "$files" | cut -f1)
  mkdir "$files/DEBIAN"
  chmod 755 "$files/DEBIAN"
  sed "s/@VERSION@/$1/; s/@SIZE@/$size/" "$here/deb/control" >"$files/DEBIAN/control"
  chmod 644 "$files/DEBIAN/control"
  for script in postinst prerm postrm; do
    cp "$here/deb/$script" "$files/DEBIAN/$script"
    chmod 755 "$files/DEBIAN/$script"
  done
  # xz: the compression that every supported dpkg reads.
  run webkit41 dpkg-deb --root-owner-group -Zxz --build "$files" "$3/banc_$1_amd64.deb" >/dev/null
  rm -rf "$files" "$out/rpmbuild-$1"
}

if [ "${2:-}" = --test ]; then
  # For smoke-test.sh: an agent and a helper that trust the test key, without
  # optimization, and no window.
  programs="$out/test/programs-$version"
  mkdir -p "$programs"
  run el8 cargo build --locked -p banc-agent --bin banc-agent --bin banc -p banc-session --bin banc-session \
    --config profile.dev.debug=false --target-dir "$root/target/linux/test"
  cp "$root/target/linux/test/debug/banc-agent" "$root/target/linux/test/debug/banc-session" "$programs/"
  # As before 0.18.0, to see an update bring it.
  [ -n "${BANC_WITHOUT_COMMAND:-}" ] || cp "$root/target/linux/test/debug/banc" "$programs/"
  cp "$here/banc-app" "$programs/"
  assemble "$version" "$programs" "$out/test"
  exit 0
fi

rm -rf "$out"
programs="$out/programs"
mkdir -p "$programs"
# The window twice, for the two interfaces of WebKitGTK. Its web pages are
# inside, as with `tauri build`.
window="cargo build --release --locked --features tauri/custom-protocol \
  --manifest-path ui/src-tauri/Cargo.toml --target-dir"
run el8 sh -c "
  set -e
  cargo build --release --locked -p banc-agent --bin banc-agent --bin banc -p banc-session --bin banc-session \
    --target-dir target/linux/el8
  packaging/linux/webkit40/build.sh target/linux/webkit40 $window target/linux/webkit40"
run webkit41 $window target/linux/webkit41
cp target/linux/el8/release/banc-agent target/linux/el8/release/banc-session \
  target/linux/el8/release/banc "$programs/"
cp target/linux/webkit40/x86_64-unknown-linux-gnu/release/banc-app "$programs/banc-app-webkit4.0"
cp target/linux/webkit41/release/banc-app "$programs/banc-app-webkit4.1"
cp "$here/banc-app" "$programs/"
assemble "$version" "$programs" "$out"
echo "packages in $out"
