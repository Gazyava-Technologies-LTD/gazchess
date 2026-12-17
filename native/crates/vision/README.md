# gazchess-vision

Модуль принимает кадр RGBA без отступов между строками. `find_board` возвращает левый верхний угол и сторону доски в пикселях. `stable` сравнивает два квадратных фрагмента перед запуском распознавания. Модуль не открывает экран и не сохраняет кадры.

Для нового захвата создайте `Recognizer` в рабочем потоке и передайте в `set_reference` известную расстановку в порядке a8…h1. `read` возвращает фигуры и подсветку **в экранном порядке**. Верхний левый угол имеет индекс 0, пустая клетка обозначается точкой. `flipped` оценивает ориентацию при старте. Зафиксируйте её на время сессии, поскольку после размена последних пешек определить направление по одному кадру не всегда возможно.

## Установка на Windows x64

Из корня репозитория выполните

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File native/crates/vision/fetch-runtime.ps1
cargo test --manifest-path native/crates/vision/Cargo.toml
```

Файл [chess-tiles-v2.onnx](assets/chess-tiles-v2.onnx) взят из `model/` пакета [@scoriiu/fenshot 0.1.6](https://www.npmjs.com/package/@scoriiu/fenshot/v/0.1.6) и встроен в программу вместе с контурами фигур тренажёра. [Лицензия на модель](assets/LICENSE-fenshot.txt) входит в комплект. Скрипт проверяет SHA-256 весов и загружает архив [Microsoft ONNX Runtime 1.32.0 для CPU](https://github.com/microsoft/onnxruntime/releases/tag/v1.32.0). После сверки SHA-256 архива он извлекает DLL и уведомления о лицензиях в локальный каталог `runtime/`.

В отладочной сборке DLL доступна из `runtime/`. Для запуска релизной сборки положите `onnxruntime.dll` рядом с исполняемым файлом. [Скрипт поставки](../../build.ps1) делает это автоматически. Распознавание работает без сети.

## Сравнение с эталоном

Синтетические проверки геометрии, тем Graphite и Carbon, калибровки и перекрытия выполняются обычным `cargo test`. Дополнительная проверка читает шесть локальных PNG и `testset-manifest.json` из `.smoke/` в корне проекта. Скриншоты в репозиторий не входят.

```powershell
cargo test --manifest-path native/crates/vision/Cargo.toml --release fenshot_corpus -- --ignored --nocapture
```
