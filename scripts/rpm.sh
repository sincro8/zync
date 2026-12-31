#!/usr/bin/env bash
# Builds the Zync RPM (packaging/rpm/zync.spec) on this machine, offline: the source tarball
# comes from the working tree (tracked and new files, not the ignored ones) and the crates are
# vendored next to it. Result in target/rpmbuild/RPMS/. Only the binary package is built.
#
#   scripts/rpm.sh
#   sudo dnf install target/rpmbuild/RPMS/x86_64/zync-*.rpm
set -euo pipefail
cd "$(dirname "$0")/.."

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
version=${version/-/\~} # 0.1.0-alpha.1 is 0.1.0~alpha.1 to rpm: older than 0.1.0
grep -qx "Version: *$version" packaging/rpm/zync.spec || { echo "a spec não está na versão $version" >&2; exit 1; }
top="$PWD/target/rpmbuild"
work="$PWD/target/rpm-sources"
rm -rf "$work" "$top"/{BUILD,BUILDROOT,RPMS,SRPMS}
mkdir -p "$top"/{SOURCES,SPECS,RPMS,SRPMS} "$work/zync-$version"

echo "==> Fontes de zync $version"
git ls-files -z --cached --others --exclude-standard \
    | xargs -0 -I{} cp --parents -- {} "$work/zync-$version/" 2>/dev/null || true
# Deleted-but-tracked files are listed by git and fail to copy; that is fine.
tar -C "$work" -czf "$top/SOURCES/zync-$version.tar.gz" "zync-$version"

echo "==> Crates vendorizados"
cargo vendor --locked --versioned-dirs "$work/vendor" >/dev/null
tar -C "$work" -czf "$top/SOURCES/zync-$version-vendor.tar.gz" vendor

echo "==> rpmbuild"
cp packaging/rpm/zync.spec "$top/SPECS/"
rpmbuild --define "_topdir $top" -bb "$top/SPECS/zync.spec"
printf '\nPacote para instalar:\n'
find "$top/RPMS" -name '*.rpm' -printf '  %p\n'
