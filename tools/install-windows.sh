#!/usr/bin/env bash
# Install locally cross-built x64 Windows executables, including the versioned
# WebView2 SDK bootstrap DLL linked by the GNU target. Do not touch system paths.
set -euo pipefail
cd "$(dirname "$0")/.."
output=${1:-bin}
[[ ! -L "$output" ]] || exit 2
mkdir -p "$output"
triple=x86_64-pc-windows-gnu
cli=${SOPHY_CLI_TARGET:-target}/$triple/release/sophy.exe
desktop=${SOPHY_DESKTOP_TARGET:-apps/desktop/src-tauri/target}/$triple/release/sophy-desktop.exe
loader_sha=86545b66cdb0603bc26b626fb9ad610cb6e71f28d468f5ea66df23b03dda96d5
loader=
for path in "${CARGO_HOME:-$HOME/.cargo}"/registry/src/*/webview2-com-sys-0.39.1/x64/WebView2Loader.dll; do
  if [[ -f "$path" && "$(sha256sum "$path"|cut -c1-64)" == "$loader_sha" ]]; then loader=$path;break;fi
done
if [[ -z "$loader" ]]; then echo 'Missing verified x64 WebView2Loader.dll from webview2-com-sys 0.39.1' >&2; exit 1;fi
tmp=$(mktemp -d "$output"/win-install.XXXXXXXX)
trap 'rm -rf -- "$tmp"' EXIT
for path in "$loader" "$cli" "$desktop";do
  file=${path##*/}
  [[ ! -d "$output/$file" && ! -L "$output/$file" ]] || exit 2
  install -m755 "$path" "$tmp/$file"
  cmp "$path" "$tmp/$file"
done
# Keep the established launcher path for automation. A new Explorer name
# also works on desktops which still cache the previous tree icon by path.
alias_path=$output/Sophy-GUI.exe
[[ ! -L "$alias_path" && ! -d "$alias_path" ]] || exit 2
if [[ -e "$alias_path" ]] && ! cmp -s "$alias_path" "$output/sophy-desktop.exe"; then
  echo "Refusing to replace an unrelated Sophy-GUI.exe" >&2
  exit 2
fi
ln "$tmp/sophy-desktop.exe" "$tmp/Sophy-GUI.exe" ||
  install -m755 "$tmp/sophy-desktop.exe" "$tmp/Sophy-GUI.exe"
if [[ -e "$output/WebView2Loader.dll" ]];then
  cmp "$output/WebView2Loader.dll" "$tmp/WebView2Loader.dll"
else
  mv -n "$tmp/WebView2Loader.dll" "$output/"
fi
for file in sophy.exe sophy-desktop.exe Sophy-GUI.exe; do mv -f "$tmp/$file" "$output/"; done
sha256sum "$output"/{sophy.exe,sophy-desktop.exe,Sophy-GUI.exe,WebView2Loader.dll}
