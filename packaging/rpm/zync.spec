# Zync — RPM for Fedora, built locally (ADR 0013, ADR 0015).
# Build with scripts/rpm.sh: it makes the source tarball and the vendored crates, so the
# build needs no network.

Name:           zync
Version:        0.1.0~alpha.3
Release:        1%{?dist}
Summary:        Google Drive client for Linux with on-demand files
License:        GPL-3.0-or-later
URL:            https://github.com/sincro8/zync
Source0:        %{name}-%{version}.tar.gz
Source1:        %{name}-%{version}-vendor.tar.gz

ExclusiveArch:  x86_64 aarch64
BuildRequires:  rust >= 1.99
BuildRequires:  cargo
BuildRequires:  python3
BuildRequires:  desktop-file-utils
BuildRequires:  systemd-rpm-macros
Requires:       fuse3
Requires:       hicolor-icon-theme
# Loaded with dlopen by the window (winit, glutin, fontique): rpm cannot see them.
Requires:       fontconfig
Requires:       libxkbcommon.so.0()(64bit)
Requires:       libwayland-client.so.0()(64bit)
Requires:       libEGL.so.1()(64bit)
Recommends:     xdg-desktop-portal
Recommends:     kf6-kwallet

# Rust binaries carry no build id notes that debugedit understands well.
%global debug_package %{nil}

%description
Zync mounts Google Drive as a folder (FUSE): files appear at once and download on
demand, with a local cache, writing back, offline folders, several accounts and Shared
drives. A tray icon and a settings window integrate it with KDE Plasma. Interface in
Portuguese, English and Spanish.

%prep
%autosetup -n %{name}-%{version}
tar -xzf %{SOURCE1}
mkdir -p .cargo
cat > .cargo/config.toml <<CARGO
[source.crates-io]
replace-with = "vendored-sources"

[source.vendored-sources]
directory = "vendor"
CARGO

%build
export CARGO_HOME=$PWD/.cargo-home
cargo build --release --locked --offline
python3 scripts/licenses.py THIRD-PARTY-LICENSES.txt

%install
install -Dm755 target/release/zyncd %{buildroot}%{_bindir}/zyncd
install -Dm755 target/release/zync %{buildroot}%{_bindir}/zync
install -Dm755 target/release/zync-tray %{buildroot}%{_bindir}/zync-tray
sed 's|^ExecStart=.*|ExecStart=%{_bindir}/zyncd|' packaging/zync.service > zync.service
install -Dm644 zync.service %{buildroot}%{_userunitdir}/zync.service
install -d %{buildroot}%{_userpresetdir}
echo "enable zync.service" > %{buildroot}%{_userpresetdir}/80-zync.preset
# The preset only takes effect at the next login: D-Bus activation starts zyncd in the
# session that is already open, on the first call from the tray or the CLI.
sed 's|^Exec=.*|Exec=%{_bindir}/zyncd|' packaging/org.zync.Daemon1.service > org.zync.Daemon1.service
install -Dm644 org.zync.Daemon1.service %{buildroot}%{_datadir}/dbus-1/services/org.zync.Daemon1.service
install -Dm644 packaging/zync-tray.desktop %{buildroot}%{_datadir}/applications/zync-tray.desktop
install -Dm644 packaging/zync-open.desktop %{buildroot}%{_datadir}/applications/zync-open.desktop
install -Dm644 packaging/zync-mime.xml %{buildroot}%{_datadir}/mime/packages/zync-mime.xml
install -Dm644 packaging/icons/hicolor/scalable/apps/zync.svg %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/zync.svg
for icon in packaging/icons/hicolor/scalable/status/*.svg; do
    install -Dm644 "$icon" %{buildroot}%{_datadir}/icons/hicolor/scalable/status/$(basename "$icon")
done

%check
desktop-file-validate %{buildroot}%{_datadir}/applications/zync-tray.desktop
desktop-file-validate %{buildroot}%{_datadir}/applications/zync-open.desktop
%{buildroot}%{_bindir}/zync-tray --version
%{buildroot}%{_bindir}/zync --version

%post
%systemd_user_post zync.service

%preun
%systemd_user_preun zync.service

%files
%license LICENSE AUTHORS THIRD-PARTY-LICENSES.txt
%doc README.md README.pt-BR.md CHANGELOG.md
%{_bindir}/zyncd
%{_bindir}/zync
%{_bindir}/zync-tray
%{_userunitdir}/zync.service
%{_userpresetdir}/80-zync.preset
%{_datadir}/dbus-1/services/org.zync.Daemon1.service
%{_datadir}/applications/zync-tray.desktop
%{_datadir}/applications/zync-open.desktop
%{_datadir}/mime/packages/zync-mime.xml
%{_datadir}/icons/hicolor/scalable/apps/zync.svg
%{_datadir}/icons/hicolor/scalable/status/zync-*-symbolic.svg

%changelog
* Wed Dec 30 2026 Sincro8 - 0.1.0~alpha.3-1
- Janela redesenhada, com a tela Início e a grade do Drive

* Wed Dec 30 2026 Sincro8 - 0.1.0~alpha.2-1
- Remover a conta revoga o acesso no Google; orientações de login

* Wed Dec 30 2026 Sincro8 - 0.1.0~alpha.1-1
- Primeira versão: mount sob demanda, escrita, pastas offline, daemon D-Bus, bandeja e janela
