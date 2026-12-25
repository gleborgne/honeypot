#!/usr/bin/env bash
# Builds the Linux packages in dist/, each with its .sha256 next to it:
#   honeypot_<version>_amd64.deb            for Ubuntu 22.04+, Debian 12+ and their relatives
#   HoneyPot-<version>-linux-x64.tar.gz     for the other systems: unpack it, run ./honeypot-desktop
# The release workflow (.github/workflows/release.yml) runs this same script, on the oldest system the
# packages must run on. Libraries needed to build: scripts/linux-build-deps.txt.
set -euo pipefail
repo=$(cd "$(dirname "$0")/.." && pwd)
dist=$repo/dist
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Builds one package of the workspace in folder $1, and prints its version and its program folder.
build() {
  echo "Building $2..." >&2
  (cd "$1" && cargo build --release --locked -p "$2" >&2 &&
    cargo metadata --no-deps --locked --format-version 1 |
    python3 -c 'import json, sys
m = json.load(sys.stdin)
print(next(p["version"] for p in m["packages"] if p["name"] == sys.argv[1]), m["target_directory"] + "/release")' "$2")
}

# The service embeds the phone page: it is built first.
echo "Building the phone page..." >&2
(cd "$repo/src/mobile-web" && npm ci >&2 && npm run build >&2 && test -f dist/index.html)

desktop=$repo/src/crates/honeypot-desktop
cli=$(build "$repo/src" honeypot-cli)
app=$(build "$desktop" honeypot-desktop)
listener=$(build "$desktop" honeypot-listener)
version=${app%% *}
if [ "${cli%% *}" != "$version" ]; then
  echo "The service is ${cli%% *} and the app $version: use scripts/release.ps1 to change the version." >&2
  exit 1
fi

# The programs stay in one folder: the app looks for the service and the listener next to itself.
name=HoneyPot-$version-linux-x64
mkdir -p "$dist" "$work/$name"
install -m755 "${app#* }/honeypot-desktop" "${cli#* }/honeypot" "${listener#* }/honeypot-listener" "$work/$name"
strip "$work/$name/honeypot-desktop" "$work/$name/honeypot" "$work/$name/honeypot-listener"
install -m644 "$repo/LICENSE-MIT" "$repo/LICENSE-APACHE" "$repo/THIRD-PARTY-NOTICES.md" "$work/$name"
tar -C "$work" --owner=0 --group=0 -czf "$dist/$name.tar.gz" "$name"

root=$work/deb
install -d "$root/DEBIAN" "$root/usr/bin" "$root/usr/lib/honeypot" "$root/usr/share/doc/honeypot"
install -m755 "$work/$name/honeypot-desktop" "$work/$name/honeypot" "$work/$name/honeypot-listener" "$root/usr/lib/honeypot"
ln -s ../lib/honeypot/honeypot-desktop ../lib/honeypot/honeypot "$root/usr/bin"
install -m644 "$repo/LICENSE-MIT" "$repo/LICENSE-APACHE" "$repo/THIRD-PARTY-NOTICES.md" "$root/usr/share/doc/honeypot"
install -Dm644 "$repo/installer/linux/honeypot.desktop" "$root/usr/share/applications/honeypot.desktop"
for size in 64 128 256 512; do
  install -Dm644 "$desktop/assets/logo/honeypot-$size.png" "$root/usr/share/icons/hicolor/${size}x$size/apps/honeypot.png"
done

# The libraries the programs are linked to. Those they open while running are added by hand below.
mkdir -p "$work/shlibs/debian"
printf 'Source: honeypot\n\nPackage: honeypot\nArchitecture: amd64\n' > "$work/shlibs/debian/control"
linked=$(cd "$work/shlibs" && dpkg-shlibdeps -O "$root/usr/lib/honeypot/honeypot-desktop" "$root/usr/lib/honeypot/honeypot" \
  "$root/usr/lib/honeypot/honeypot-listener")
# `~` sorts 0.2.0~beta.1 before 0.2.0.
debian_version=${version/-/\~}
cat > "$root/DEBIAN/control" <<EOF
Package: honeypot
Version: $debian_version
Architecture: amd64
Maintainer: HoneyPot <noreply@github.com>
Homepage: https://github.com/gleborgne/honeypot
Section: devel
Priority: optional
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Depends: ${linked#shlibs:Depends=}, libvulkan1, xdg-utils
Recommends: git, mesa-vulkan-drivers
Description: Orchestrator of coding agents
 Runs coding agents (Claude Code, Codex...) on your projects: tasks, multi-step
 recipes, human decisions.
EOF
deb=honeypot_${debian_version}_amd64.deb
# GitHub replaces a `~` in the name of a release file: the file keeps the plain version.
deb=${deb/\~/-}
dpkg-deb --root-owner-group --build "$root" "$dist/$deb"

cd "$dist"
for file in "$name.tar.gz" "$deb"; do sha256sum "$file" > "$file.sha256"; done
echo "Packages ready: $dist/$deb and $dist/$name.tar.gz"
