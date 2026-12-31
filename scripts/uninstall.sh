#!/usr/bin/env bash
# Remove o que o scripts/install.sh instalou. Contas, cache e configuração ficam, para uma
# reinstalação continuar de onde parou, a não ser com --purge.
#
#   scripts/uninstall.sh           # para o zyncd (desmonta as pastas) e remove os arquivos instalados
#   scripts/uninstall.sh --purge   # também apaga config, bancos, cache, staging e os tokens do cofre
#
# Com --purge, alterações que ainda não subiram para o Drive (staging) se perdem: o script
# pergunta antes.
set -euo pipefail

purge=0
for arg in "$@"; do
    case "$arg" in
        --purge) purge=1 ;;
        -h|--help) sed -n '2,9p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "argumento desconhecido: $arg" >&2; exit 2 ;;
    esac
done

data_home="${XDG_DATA_HOME:-$HOME/.local/share}"
config_home="${XDG_CONFIG_HOME:-$HOME/.config}"
cache_home="${XDG_CACHE_HOME:-$HOME/.cache}"
bin_dir="$HOME/.local/bin"

if [ "$purge" = 1 ]; then
    staged=$(find "$data_home/zync" -path '*/staging/*' -type f 2>/dev/null | wc -l)
    printf 'Isto apaga a configuração, os bancos, o cache e os tokens do Zync.\n'
    [ "$staged" -gt 0 ] && printf 'Há %s arquivo(s) em staging que talvez ainda não estejam no Drive.\n' "$staged"
    read -r -p 'Continuar? [s/N] ' answer
    case "$answer" in s|S|sim|y|Y) ;; *) echo "nada foi feito"; exit 1 ;; esac
fi

echo "==> Parando a bandeja e o zyncd"
pkill -x zync-tray 2>/dev/null || true
if systemctl --user list-unit-files zync.service >/dev/null 2>&1; then
    systemctl --user disable --now zync 2>/dev/null || true
fi
rm -f "$config_home/systemd/user/zync.service" "$data_home/dbus-1/services/org.zync.Daemon1.service"
systemctl --user daemon-reload 2>/dev/null || true

echo "==> Removendo binários, atalhos, tipo MIME, ícones e autostart"
rm -f "$bin_dir/zyncd" "$bin_dir/zync" "$bin_dir/zync-tray"
rm -f "$data_home/applications/zync-tray.desktop" "$data_home/applications/zync-open.desktop"
rm -f "$data_home/mime/packages/zync-mime.xml"
rm -f "$data_home/icons/hicolor/scalable/apps/zync.svg" "$data_home"/icons/hicolor/scalable/status/zync-*-symbolic.svg
rm -f "$config_home/autostart/zync-tray.desktop"
rm -f "$data_home/zync/LICENSE" "$data_home/zync/THIRD-PARTY-LICENSES.txt"
update-mime-database "$data_home/mime" >/dev/null 2>&1 || true
update-desktop-database "$data_home/applications" >/dev/null 2>&1 || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -f -t -q "$data_home/icons/hicolor" 2>/dev/null || true
command -v kbuildsycoca6 >/dev/null && kbuildsycoca6 >/dev/null 2>&1 || true
dbus-send --session --type=signal /KIconLoader org.kde.KIconLoader.iconChanged int32:0 2>/dev/null || true

if [ "$purge" = 1 ]; then
    echo "==> Apagando configuração, dados, cache e tokens"
    rm -rf "$config_home/zync" "$data_home/zync" "$cache_home/zync"
    command -v secret-tool >/dev/null && secret-tool clear service zync 2>/dev/null || true
    # Empty mount points left behind (never a folder with files).
    find "$HOME/Google Drive" -mindepth 1 -maxdepth 1 -type d -empty -delete 2>/dev/null || true
    rmdir "$HOME/Google Drive" 2>/dev/null || true
fi
echo "Zync removido."
[ "$purge" = 0 ] && echo "Contas, cache e configuração ficaram (use --purge para apagar)."
exit 0
