//! Adapter for existing game, capture and engine workers. Keep the original
//! event in the workbench and localize it on each render, including tooltips.
use crate::{tr, tr_format};

pub fn outcome(result: &str) -> &str {
    tr(match result {
        "Мат. Победили чёрные" => "game.black_wins",
        "Мат. Победили белые" => "game.white_wins",
        "Ничья. Пат" => "game.stalemate",
        "Ничья. Недостаточно фигур" => "game.insufficient",
        "Ничья. Правило 50 ходов" => "game.fifty",
        "Ничья. Троекратное повторение" => "game.repetition",
        _ => return result,
    })
}

pub fn fen_error(message: &str) -> &'static str {
    match message {
        "Невозможная позиция. Проверь фигуры, очередь хода и права на рокировку." => {
            "fen.impossible"
        }
        _ => "fen.invalid",
    }
}

/// A short translated description. The full technical details are available on hover.
pub struct Notice {
    pub text: String,
    pub hint: String,
}

impl Notice {
    pub fn plain(text: impl Into<String>) -> Self {
        let text = text.into();
        Self {
            hint: text.clone(),
            text,
        }
    }

    fn error(key: &str, detail: &str) -> Self {
        let text = tr(key);
        Self {
            text: text.into(),
            hint: format!("{text}\n{detail}"),
        }
    }
}

fn capture_error(reason: &str, fallback: &str) -> Notice {
    if reason.starts_with("sources.") {
        return Notice::plain(tr(reason));
    }
    let key = match reason {
        "Проверь границы доски и разрешение экрана." => {
            "notice.bounds"
        }
        "Для захвата войди в сеанс X11. Ручной разбор доступен в XWayland." => {
            "notice.x11"
        }
        "Нет выбранного экрана X11." => "notice.monitor",
        "Недоступен формат изображения X11." => "notice.format",
        "Изменились параметры экрана. Повтори поиск." => {
            "notice.changed"
        }
        _ if reason.starts_with("Изменилось разрешение монитора") => {
            return Notice::error("notice.changed", reason);
        }
        _ => return Notice::error(fallback, reason),
    };
    Notice::plain(tr(key))
}

pub fn notice(message: &str, capture: bool) -> Notice {
    if message.starts_with("sources.")
        || message.starts_with("vision.")
        || message.starts_with("library.")
        || matches!(
            message,
            "review.graph_saved" | "review.graph_error" | "vision_package.busy"
        )
    {
        return Notice::plain(tr(message));
    }
    if let Some(name) = message
        .strip_prefix("Не найден ")
        .and_then(|s| s.strip_suffix(". Проверь комплект GazChess."))
    {
        return Notice::plain(tr_format("notice.missing", &[("name", name)]));
    }
    if let Some(detail) = message.strip_prefix("Не удалось запустить захват. ")
    {
        return capture_error(detail, "notice.start");
    }
    if let Some(detail) = message.strip_prefix("Захват прерван. ") {
        return capture_error(detail, "notice.interrupted");
    }
    if let Some(detail) = message.strip_prefix("UCI startup · ") {
        return Notice::error("power.startup", detail);
    }
    if let Some(detail) = message.strip_prefix("UCI search · ") {
        return Notice::error("power.failure", detail);
    }
    if let Some(detail) = message.strip_prefix("Не удалось запустить Stockfish · ")
    {
        return Notice::error("notice.stockfish", detail);
    }
    if let Some(detail) = message.strip_prefix("Stockfish остановился · ") {
        match detail {
            "нет ответа" => return Notice::plain(tr("notice.timeout")),
            "нелегальный ход" => return Notice::plain(tr("notice.illegal")),
            _ => return Notice::error("notice.engine_stopped", detail),
        }
    }
    let key = match message {
        "power.untrusted" => "power.untrusted",
        "UCI timeout" => "power.timeout",
        "UCI illegal move" => "power.illegal",
        "FEN скопирован" => "fen.copied",
        "Некорректная позиция FEN" => "fen.invalid",
        "В начальной позиции ходят белые." => "game.first",
        "Ходит сторона под шахом." => "game.in_check",
        "Ход не подтверждён. Проверь доску или повтори поиск." => {
            "notice.move"
        }
        "Проверь фигуры" => "notice.check_pieces",
        "Невозможная позиция. Проверь распознавание фигур." => {
            "notice.position"
        }
        "Не удалось распознать все 64 клетки." => "notice.squares",
        "Захват завершён" => "notice.stopped",
        "Нет кадров с экрана. Повтори поиск." => "notice.no_frames",
        "Нет новых кадров. Жду доску." => "notice.waiting",
        "Покажи все 64 клетки или выдели доску рамкой." => {
            "notice.show"
        }
        "Кадр меняется. Жду неподвижную доску." => "notice.moving",
        "Некорректный кадр доски." => "notice.frame",
        "Доска перекрыта или сместилась. Проверь рамку." => {
            "notice.covered"
        }
        "Фигуры неясны. Выдели доску без рамки." => "notice.unclear",
        "Недостаточно памяти." => "notice.memory",
        "Некорректный ответ Fenshot." => "notice.fenshot",
        _ if capture => return Notice::error("notice.recognition", message),
        _ => return Notice::error("notice.window", message),
    };
    Notice::plain(tr(key))
}
