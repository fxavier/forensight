# C10: correr em Windows 10/11 x64 real, com rustup e Python 3 instalados.
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
function Run { & $args[0] @($args[1..($args.Length - 1)]); if ($LASTEXITCODE -ne 0) { throw "Falhou: $args" } }
Run python fixtures/gen.py fixtures/out
Run python fixtures/seeds.py fixtures/seeds
$env:CARGO_TARGET_DIR = "$PSScriptRoot\target-wasm"
Push-Location crates/guest
Run cargo build --release --target wasm32-unknown-unknown
Pop-Location
Remove-Item Env:CARGO_TARGET_DIR
Run cargo test --release -p runner -p vault --tests
Run cargo build --release -p runner
Run .\target\release\runner.exe check fixtures/out
Run .\target\release\runner.exe fuzz fixtures/seeds native 100000 10
Run .\target\release\runner.exe fuzz fixtures/seeds sandbox 10000 12
Write-Host 'C10: tudo verde'
