#!/usr/bin/env bash
# INST-001 num macOS ou Linux descartável: instala, arranca, adultera, repara e desinstala. Corre na CI; numa máquina
# com casos, não: arranca o produto, que usa o keystore de quem o corre.
# Em Linux, precisa de um ecrã e de um Secret Service (veja .github/workflows/ci.yml).
set -euo pipefail

command -v lsof > /dev/null || { echo "Falta o lsof."; exit 1; }
installer="${1:?Uso: test-installer.sh <instalador> [imagem da janela]}"
shot="${2:-}"
[[ "${CI:-}" == true ]] || { echo "Só na CI, ou com CI=true numa máquina descartável."; exit 1; }

ok() { echo "ok: $1"; }
fail() { echo "FALHOU: $1"; exit 1; }
# Espera até a condição ser verdade.
until_true() {
  local what="$1"; shift
  for _ in $(seq 1 240); do
    if "$@"; then ok "$what"; return; fi
    sleep 0.25
  done
  fail "esgotado o tempo: $what"
}

if [[ "$(uname)" == Darwin ]]; then
  bin=/Applications/ForenSight.app/Contents/MacOS
  resources=/Applications/ForenSight.app/Contents/Resources
  data="$HOME/Library/Application Support/mz.forensight.desktop"
  install() {
    local volume
    volume="$(mktemp -d)"
    hdiutil attach -quiet -nobrowse -readonly -mountpoint "$volume" "$installer"
    rm -rf /Applications/ForenSight.app
    cp -R "$volume/ForenSight.app" /Applications/
    hdiutil detach -quiet "$volume"
  }
  uninstall() { rm -rf /Applications/ForenSight.app; }
  as_root() { "$@"; }
else
  bin=/usr/bin
  resources=/usr/lib/ForenSight
  data="${XDG_DATA_HOME:-$HOME/.local/share}/mz.forensight.desktop"
  # --reinstall: a mesma versão por cima repara.
  install() { sudo apt-get install -y -q --reinstall --no-install-recommends "$(realpath "$installer")"; }
  uninstall() { sudo apt-get remove -y -q "$(dpkg-deb -f "$installer" Package)"; }
  as_root() { sudo "$@"; }
fi

running() { pgrep -f "^$bin/$1( |\$)" > /dev/null; }
stopped() { ! running "$1"; }
has() { [[ -e "$1" ]]; }
app=
start() { "$bin/forensight-desktop" & app=$!; }
stop() {
  kill -9 "$app"
  wait "$app" 2> /dev/null || true
  until_true "o broker acaba com a aplicação" stopped forensight-runtime
}

has "$data" && fail "esta máquina já tem dados do ForenSight"
install
for name in forensight-desktop forensight-runtime forensight-verify; do
  [[ -x "$bin/$name" ]] || fail "falta $name"
done
for name in components sbom-forensight-desktop sbom-forensight-runtime sbom-forensight-verify sbom-interface; do
  has "$resources/$name.json" || fail "falta $name.json"
done
ok "os programas, o manifesto e os SBOM foram instalados"
if [[ "$(uname)" == Darwin ]]; then
  codesign --verify --deep --strict /Applications/ForenSight.app
  ok "a assinatura da aplicação confere"
fi

start
until_true "o broker arranca" running forensight-runtime
until_true "a base de dados é criada" has "$data/app.db"
sleep 8
running forensight-desktop || fail "a aplicação fechou-se"
if [[ -n "$shot" ]]; then
  if [[ "$(uname)" == Darwin ]]; then screencapture -x "$shot"; else import -window root "$shot"; fi
fi
pids="$(pgrep -f "^$bin/forensight-(desktop|runtime)( |\$)" | paste -sd, -)"
[[ "$pids" == *,* ]] || fail "não estão a correr a aplicação e o broker"
# Conta o que ele diz: também acaba com erro quando não encontra nada, ou se um dos processos já acabou.
open="$(lsof -nP -a -iTCP -p "$pids" || true)"
[[ -z "$open" ]] || { echo "$open"; fail "há ligações ou portas TCP"; }
for name in forensight-desktop forensight-runtime; do
  running "$name" || fail "$name fechou-se"
done
ok "nem ligações nem portas TCP da aplicação e do broker"
stop

# Um byte a mais, e o broker nunca corre.
printf x | as_root tee -a "$bin/forensight-runtime" > /dev/null
start
for _ in $(seq 1 150); do
  running forensight-runtime && fail "correu um broker adulterado"
  sleep 0.1
done
running forensight-desktop || fail "com o broker adulterado, a aplicação fechou-se"
ok "com o broker adulterado, a aplicação abre e não o arranca"
stop

# Instalar por cima repara, e os dados ficam.
mkdir -p "$data/cases/prova"
echo evidência > "$data/cases/prova/case.db"
install
start
until_true "depois de reinstalar, o broker volta a arrancar" running forensight-runtime
stop
uninstall
has "$bin/forensight-desktop" && fail "a aplicação continua instalada"
has "$data/cases/prova/case.db" || fail "desinstalar apagou os casos"
has "$data/app.db" || fail "desinstalar apagou as contas"
ok "desinstalar tira o programa e conserva os casos"
