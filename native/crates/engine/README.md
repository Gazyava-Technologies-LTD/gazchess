# Stockfish 19

Запустите из корня проекта в Windows x64

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File native/crates/engine/provision.ps1
cargo test --manifest-path native/crates/engine/Cargo.toml -- --include-ignored
```

Скрипт загружает [официальный архив Windows x86-64 Universal](https://github.com/official-stockfish/Stockfish/releases/download/sf_19/stockfish-windows-x86-64-universal.zip), проверяет SHA-256 из [релиза sf_19](https://github.com/official-stockfish/Stockfish/releases/tag/sf_19) и сохраняет локальную копию в `target/sf19.zip`. Сеть NNUE встроена. Анализ работает без интернета.

Для переносимой сборки скопируйте **всё содержимое** `runtime/` в папку `engine/` рядом с `gazchess.exe`. В ней находятся переименованный `stockfish.exe`, лицензия GPLv3 в `Copying.txt`, список авторов `AUTHORS`, исходники и скрипты этой же сборки в `src/` и `scripts/`. Инструкция по сборке есть в `wiki/Compiling-from-source.md`. [Исходники на GitHub](https://github.com/official-stockfish/Stockfish/tree/sf_19).
