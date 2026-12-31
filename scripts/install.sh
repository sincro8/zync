#!/usr/bin/env bash
# Instala o Zync para o usuário atual, a partir do código-fonte (sem root):
#   ~/.local/bin/{zyncd,zync,zync-tray}, a unit do systemd --user e a ativação D-Bus, o atalho
#   no menu, o tipo MIME dos .gdoc e afins, os ícones e as licenças.
#
#   scripts/install.sh              # compila em release e instala; reinicia o zyncd se ele já roda
#   scripts/install.sh --no-build   # instala o que já está em target/release
#
# Desinstalar: scripts/uninstall.sh.
set -euo pipefail
cd "$(dirname "$0")/.."

build=1
for arg in "$@"; do
    case "$arg" in
        --no-build) build=0 ;;
        -h|--help) sed -n '2,9p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "argumento desconhecido: $arg" >&2; exit 2 ;;
    esac
done

data_home="${XDG_DATA_HOME:-$HOME/.local/share}"
config_home="${XDG_CONFIG_HOME:-$HOME/.config}"
bin_dir="$HOME/.local/bin"

step() { printf '\n==> %s\n' "$*"; }
warn() { printf 'aviso: %s\n' "$*" >&2; }

step "Conferindo o sistema"
command -v fusermount3 >/dev/null || { echo "falta o fusermount3 (pacote fuse3)" >&2; exit 1; }
command -v systemctl >/dev/null || { echo "falta o systemd" >&2; exit 1; }
# Not grep -q: it stops reading early, and pipefail would take the SIGPIPE for "not found".
busctl --user list 2>/dev/null | grep org.freedesktop.secrets >/dev/null \
    || warn "nenhum Secret Service na sessão: os tokens vão para um arquivo 0600 em $config_home/zync/tokens"

if [ "$build" = 1 ]; then
    step "Compilando (release)"
    cargo build --release --locked
fi
for binary in zyncd zync zync-tray; do
    [ -x "target/release/$binary" ] || { echo "falta target/release/$binary: rode sem --no-build" >&2; exit 1; }
done

step "Binários em $bin_dir"
install -Dm755 target/release/zyncd target/release/zync target/release/zync-tray -t "$bin_dir/"
case ":$PATH:" in
    *":$bin_dir:"*) ;;
    *) warn "$bin_dir não está no PATH; o menu e o systemd usam o caminho completo, o terminal não" ;;
esac

step "Atalho no menu, tipo MIME e ícones"
install -Dm644 packaging/zync-tray.desktop packaging/zync-open.desktop -t "$data_home/applications/"
install -Dm644 packaging/zync-mime.xml "$data_home/mime/packages/zync-mime.xml"
mkdir -p "$data_home/icons"
cp -r packaging/icons/hicolor "$data_home/icons/"
update-mime-database "$data_home/mime" >/dev/null
update-desktop-database "$data_home/applications" >/dev/null 2>&1 || true
# A stale cache hides the new icons from the launcher.
if command -v gtk-update-icon-cache >/dev/null; then
    gtk-update-icon-cache -f -t -q "$data_home/icons/hicolor" || true
fi
command -v kbuildsycoca6 >/dev/null && kbuildsycoca6 >/dev/null 2>&1 || true
# Running KDE programs (the panel among them) cache icon lookups: tell them the icons changed.
dbus-send --session --type=signal /KIconLoader org.kde.KIconLoader.iconChanged int32:0 2>/dev/null || true
for type in document spreadsheet presentation drawing form; do
    xdg-mime default zync-open.desktop "application/vnd.google-apps.$type" 2>/dev/null || true
done

step "Licenças em $data_home/zync"
install -Dm644 LICENSE "$data_home/zync/LICENSE"
python3 scripts/licenses.py "$data_home/zync/THIRD-PARTY-LICENSES.txt" >/dev/null

step "Serviço zyncd (systemd --user)"
install -Dm644 packaging/zync.service "$config_home/systemd/user/zync.service"
# D-Bus activation: a call from the tray or the CLI starts the unit if it is not running.
mkdir -p "$data_home/dbus-1/services"
sed "s|^Exec=.*|Exec=$bin_dir/zyncd|" packaging/org.zync.Daemon1.service \
    > "$data_home/dbus-1/services/org.zync.Daemon1.service"
systemctl --user daemon-reload
if systemctl --user is-active --quiet zync; then
    echo "o zyncd já rodava: reiniciando com o binário novo (as pastas são desmontadas e montadas de novo)"
    systemctl --user restart zync
else
    systemctl --user enable --now zync
fi
systemctl --user enable zync >/dev/null 2>&1 || true

step "Bandeja"
if pgrep -x zync-tray >/dev/null; then
    pkill -x zync-tray || true
    sleep 1
fi
setsid -f "$bin_dir/zync-tray" --hidden >/dev/null 2>&1 || warn "não foi possível abrir a bandeja agora; ela abre no próximo login"

config="$config_home/zync/config.toml"
if [ ! -f "$config" ] || ! grep -q '^client_id *= *"[^"]' "$config"; then
    printf '\nFalta o cliente OAuth do Google: crie-o como em docs/06-google-oauth.md e preencha [oauth] em %s.\n' "$config"
fi
printf '\nZync instalado. Para entrar com uma conta: janela do Zync › "Entrar com o Google" (ou zync login).\n'
