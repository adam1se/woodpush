use chess::{Board, BoardStatus, ChessMove, Color, File, MoveGen, Piece, Rank, Square};
use eframe::egui::{self, Color32, CornerRadius, Sense, Stroke};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::mpsc::{Receiver, TryRecvError},
    time::Duration,
};

use crate::{
    engine::{
        AnalysisReply, AnalysisService, CancelHandle, Difficulty, Evaluation, MoveResult, Score,
        default_engine_path, spawn_move_request,
    },
    game::{Game, opposite, san_line},
    theme::{self, accent_button, card, heading, muted, pill},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum AnalysisSpeed {
    Fast,
    Deep,
}

impl AnalysisSpeed {
    fn movetime_ms(self) -> u64 {
        match self {
            Self::Fast => 400,
            Self::Deep => 1200,
        }
    }
}

pub struct Woodpush {
    game: Game,
    selected: Option<Square>,
    textures: HashMap<&'static str, egui::TextureHandle>,
    engine_path: PathBuf,
    difficulty: Difficulty,
    opponent_rx: Option<Receiver<MoveResult>>,
    opponent_cancel: Option<CancelHandle>,
    opponent_id: u64,
    engine_thinking: bool,
    opponent_error: Option<String>,
    analysis: AnalysisService,
    evaluations: HashMap<usize, Evaluation>,
    analysis_enabled: bool,
    analysis_speed: AnalysisSpeed,
    analysis_cancel: Option<CancelHandle>,
    analysis_pending: Option<usize>,
    analysis_error: Option<String>,
    show_best_arrow: bool,
    message: String,
    tilt: egui::Vec2,
    last_pointer_pos: Option<egui::Pos2>,
    last_auto_scroll: Option<usize>,
}

impl Woodpush {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply(&cc.egui_ctx);
        let mut textures = HashMap::new();
        let pieces: [(&'static str, &[u8]); 12] = [
            (
                "white_king",
                include_bytes!("../assets/pieces/white_king.webp"),
            ),
            (
                "white_queen",
                include_bytes!("../assets/pieces/white_queen.webp"),
            ),
            (
                "white_rock",
                include_bytes!("../assets/pieces/white_rock.webp"),
            ),
            (
                "white_bishop",
                include_bytes!("../assets/pieces/white_bishop.webp"),
            ),
            (
                "white_knight",
                include_bytes!("../assets/pieces/white_knight.webp"),
            ),
            (
                "white_pawn",
                include_bytes!("../assets/pieces/white_pawn.webp"),
            ),
            (
                "black_king",
                include_bytes!("../assets/pieces/black_king.webp"),
            ),
            (
                "black_queen",
                include_bytes!("../assets/pieces/black_queen.webp"),
            ),
            (
                "black_rock",
                include_bytes!("../assets/pieces/black_rock.webp"),
            ),
            (
                "black_bishop",
                include_bytes!("../assets/pieces/black_bishop.webp"),
            ),
            (
                "black_knight",
                include_bytes!("../assets/pieces/black_knight.webp"),
            ),
            (
                "black_pawn",
                include_bytes!("../assets/pieces/black_pawn.webp"),
            ),
        ];
        for (name, bytes) in pieces {
            if let Ok(img) = image::load_from_memory(bytes) {
                let rgba = img.to_rgba8();
                let size = [rgba.width() as usize, rgba.height() as usize];
                let color_image = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                textures.insert(
                    name,
                    cc.egui_ctx
                        .load_texture(name, color_image, egui::TextureOptions::LINEAR),
                );
            }
        }
        let engine_path = default_engine_path();
        let mut app = Self {
            game: Game::default(),
            selected: None,
            textures,
            engine_path: engine_path.clone(),
            difficulty: Difficulty::Medium,
            opponent_rx: None,
            opponent_cancel: None,
            opponent_id: 0,
            engine_thinking: false,
            opponent_error: None,
            analysis: AnalysisService::new(engine_path),
            evaluations: HashMap::new(),
            analysis_enabled: true,
            analysis_speed: AnalysisSpeed::Fast,
            analysis_cancel: None,
            analysis_pending: None,
            analysis_error: None,
            show_best_arrow: true,
            message: "Ваш ход. Белые начинают.".into(),
            tilt: egui::Vec2::ZERO,
            last_pointer_pos: None,
            last_auto_scroll: None,
        };
        app.request_analysis();
        app
    }

    fn current_evaluation(&self) -> Option<&Evaluation> {
        let ply = self.game.view();
        let evaluation = self.evaluations.get(&ply)?;
        if evaluation.fen == self.game.displayed_board().to_string() {
            Some(evaluation)
        } else {
            None
        }
    }

    fn current_score(&self) -> Option<Score> {
        let board = self.game.displayed_board();
        match board.status() {
            BoardStatus::Checkmate => Some(Score::Mate(0)),
            BoardStatus::Stalemate => Some(Score::Centipawns(0)),
            BoardStatus::Ongoing => self.current_evaluation().map(|e| e.score),
        }
    }

    fn cancel_opponent(&mut self) {
        if let Some(cancel) = &self.opponent_cancel {
            cancel.cancel();
        }
        self.opponent_cancel = None;
        self.opponent_rx = None;
        self.engine_thinking = false;
    }

    fn start_opponent(&mut self) {
        self.cancel_opponent();
        self.opponent_error = None;
        let board = self.game.live_board();
        if board.status() != BoardStatus::Ongoing || board.side_to_move() != Color::Black {
            return;
        }
        self.opponent_id += 1;
        let cancel = CancelHandle::new();
        self.opponent_cancel = Some(cancel.clone());
        self.opponent_rx = Some(spawn_move_request(
            self.engine_path.clone(),
            board,
            self.difficulty,
            self.opponent_id,
            cancel,
        ));
        self.engine_thinking = true;
        self.message = format!("Stockfish думает · {}…", self.difficulty.label());
    }

    fn request_analysis(&mut self) {
        if let Some(cancel) = &self.analysis_cancel {
            cancel.cancel();
        }
        self.analysis_cancel = None;
        self.analysis_pending = None;
        self.analysis_error = None;
        if !self.analysis_enabled {
            return;
        }
        let ply = self.game.view();
        let board = self.game.displayed_board();
        if board.status() != BoardStatus::Ongoing {
            return;
        }
        if self.current_evaluation().is_some() {
            return;
        }
        let cancel = CancelHandle::new();
        self.analysis_cancel = Some(cancel.clone());
        self.analysis_pending = Some(ply);
        self.analysis.submit(crate::engine::AnalysisJob {
            ply,
            board,
            movetime_ms: self.analysis_speed.movetime_ms(),
            cancel,
        });
    }

    fn poll_workers(&mut self) {
        let move_result = match &self.opponent_rx {
            Some(rx) => match rx.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(MoveResult {
                    id: self.opponent_id,
                    result: Err("Поток движка завершился".into()),
                }),
            },
            None => None,
        };
        if let Some(result) = move_result {
            self.opponent_rx = None;
            self.opponent_cancel = None;
            self.engine_thinking = false;
            if result.id == self.opponent_id {
                match result.result {
                    Ok(chess_move) => {
                        if self.game.push_move(chess_move) {
                            self.selected = None;
                            self.message = self.status_text();
                            if self.game.is_live() {
                                self.request_analysis();
                            }
                        } else {
                            self.opponent_error = Some("Движок вернул невозможный ход".into());
                            self.message = self.opponent_error.clone().unwrap();
                        }
                    }
                    Err(error) => {
                        self.opponent_error = Some(error);
                        self.message = format!(
                            "Ошибка Stockfish: {}",
                            self.opponent_error.as_ref().unwrap()
                        );
                    }
                }
            }
        }

        loop {
            match self.analysis.results.try_recv() {
                Ok(AnalysisReply::Ok(evaluation)) => {
                    let valid = self
                        .game
                        .position(evaluation.ply)
                        .map(|board| board.to_string() == evaluation.fen)
                        .unwrap_or(false);
                    if valid {
                        if evaluation.ply == self.game.view() {
                            self.analysis_pending = None;
                            self.analysis_error = None;
                        }
                        self.evaluations.insert(evaluation.ply, evaluation);
                    }
                }
                Ok(AnalysisReply::Err { ply, message }) => {
                    if self.analysis_enabled && ply == self.game.view() {
                        self.analysis_pending = None;
                        self.analysis_error = Some(message);
                    }
                }
                Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
            }
        }
    }

    fn new_game(&mut self) {
        self.cancel_opponent();
        self.opponent_id += 1;
        if let Some(cancel) = &self.analysis_cancel {
            cancel.cancel();
        }
        self.analysis_cancel = None;
        self.analysis_pending = None;
        self.analysis_error = None;
        self.opponent_error = None;
        self.game = Game::default();
        self.evaluations.clear();
        self.selected = None;
        self.last_auto_scroll = None;
        self.message = "Новая партия. Ваш ход.".into();
        self.request_analysis();
    }

    fn navigate_to(&mut self, ply: usize) {
        if ply == self.game.view() {
            return;
        }
        self.game.navigate(ply);
        self.selected = None;
        self.last_auto_scroll = None;
        self.request_analysis();
    }

    fn status_text(&self) -> String {
        let board = self.game.live_board();
        match board.status() {
            BoardStatus::Checkmate => {
                if board.side_to_move() == Color::White {
                    "Мат · Stockfish победил".into()
                } else {
                    "Мат · вы победили".into()
                }
            }
            BoardStatus::Stalemate => "Пат · ничья".into(),
            BoardStatus::Ongoing => {
                if !self.game.is_live() {
                    format!(
                        "Просмотр истории · {}/{}",
                        self.game.view(),
                        self.game.moves().len()
                    )
                } else if board.side_to_move() == Color::White {
                    "Ваш ход".into()
                } else if self.engine_thinking {
                    format!("Stockfish думает · {}…", self.difficulty.label())
                } else {
                    "Ход чёрных".into()
                }
            }
        }
    }

    fn handle_square(&mut self, square: Square) {
        if !self.game.is_live() {
            self.message =
                "Вы просматриваете историю. Нажмите «К партии», чтобы продолжить.".into();
            return;
        }
        let board = self.game.live_board();
        if board.status() != BoardStatus::Ongoing || board.side_to_move() != Color::White {
            return;
        }
        if let Some(from) = self.selected {
            let found = MoveGen::new_legal(&board)
                .find(|m| m.get_source() == from && m.get_dest() == square);
            if let Some(mut chess_move) = found {
                if board.piece_on(from) == Some(Piece::Pawn) && square.get_rank() == Rank::Eighth {
                    chess_move = ChessMove::new(from, square, Some(Piece::Queen));
                }
                if self.game.push_move(chess_move) {
                    self.selected = None;
                    self.request_analysis();
                    self.start_opponent();
                }
                return;
            }
        }
        if board.color_on(square) == Some(Color::White) {
            self.selected = Some(square);
        } else {
            self.selected = None;
        }
    }

    fn square_from_pos(rect: egui::Rect, pos: egui::Pos2) -> Option<Square> {
        if !rect.contains(pos) {
            return None;
        }
        let cell = rect.width() / 8.0;
        let col = ((pos.x - rect.left()) / cell) as usize;
        let row = ((pos.y - rect.top()) / cell) as usize;
        if row >= 8 || col >= 8 {
            return None;
        }
        Some(Square::make_square(
            Rank::from_index(7 - row),
            File::from_index(col),
        ))
    }

    fn piece_filename(piece: Piece, color: Color) -> &'static str {
        match (piece, color) {
            (Piece::King, Color::White) => "white_king",
            (Piece::Queen, Color::White) => "white_queen",
            (Piece::Rook, Color::White) => "white_rock",
            (Piece::Bishop, Color::White) => "white_bishop",
            (Piece::Knight, Color::White) => "white_knight",
            (Piece::Pawn, Color::White) => "white_pawn",
            (Piece::King, Color::Black) => "black_king",
            (Piece::Queen, Color::Black) => "black_queen",
            (Piece::Rook, Color::Black) => "black_rock",
            (Piece::Bishop, Color::Black) => "black_bishop",
            (Piece::Knight, Color::Black) => "black_knight",
            (Piece::Pawn, Color::Black) => "black_pawn",
        }
    }

    fn draw_tilted_piece(
        painter: &egui::Painter,
        texture: &egui::TextureHandle,
        rect: egui::Rect,
        tilt: egui::Vec2,
    ) {
        let center = rect.center();
        let shear_x = tilt.x * 0.22;
        let shear_y = tilt.y * 0.22;
        let corners = [
            (rect.left_top(), egui::pos2(0.0, 0.0)),
            (rect.right_top(), egui::pos2(1.0, 0.0)),
            (rect.right_bottom(), egui::pos2(1.0, 1.0)),
            (rect.left_bottom(), egui::pos2(0.0, 1.0)),
        ];
        let mut mesh = egui::epaint::Mesh::with_texture(texture.id());
        for (position, uv) in corners {
            let local = position - center;
            mesh.vertices.push(egui::epaint::Vertex {
                pos: egui::pos2(
                    center.x + local.x - shear_x * local.y,
                    center.y + local.y - shear_y * local.x,
                ),
                uv,
                color: Color32::WHITE,
            });
        }
        mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
        painter.add(mesh);
    }

    fn draw_board(&mut self, ui: &mut egui::Ui, board_size: f32) {
        let board = self.game.displayed_board();
        let interactive = self.game.is_live()
            && board.status() == BoardStatus::Ongoing
            && board.side_to_move() == Color::White;
        let legal_moves: Vec<ChessMove> = MoveGen::new_legal(&board).collect();
        let selected = if interactive { self.selected } else { None };
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(board_size, board_size), Sense::click_and_drag());
        let cell = board_size / 8.0;
        let pointer_pos = ui.ctx().input(|i| i.pointer.interact_pos());
        let dragging = response.dragged() && interactive;
        let dt = ui.input(|i| i.unstable_dt).clamp(1.0 / 240.0, 1.0 / 20.0);
        let mut target_tilt = egui::Vec2::ZERO;
        if dragging {
            if let Some(pos) = pointer_pos {
                if let Some(last) = self.last_pointer_pos {
                    let velocity = (pos - last) / dt;
                    target_tilt = egui::vec2(
                        (velocity.x / 900.0).clamp(-1.0, 1.0),
                        (velocity.y / 900.0).clamp(-1.0, 1.0),
                    );
                }
                self.last_pointer_pos = Some(pos);
            }
        } else {
            self.last_pointer_pos = None;
        }
        let smoothing = 1.0 - (-dt * 14.0).exp();
        self.tilt += (target_tilt - self.tilt) * smoothing;
        if dragging || self.tilt.length() > 0.005 {
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        }

        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(4), theme::DARK_SQUARE);
        let last_move = if self.game.view() > 0 {
            Some(self.game.moves()[self.game.view() - 1].chess_move)
        } else {
            None
        };
        let checked_king = if board.checkers().popcnt() > 0 {
            Some(board.king_square(board.side_to_move()))
        } else {
            None
        };

        for row in 0..8 {
            for col in 0..8 {
                let square = Square::make_square(Rank::from_index(7 - row), File::from_index(col));
                let light = (row + col) % 2 == 0;
                let mut color = if light {
                    theme::LIGHT_SQUARE
                } else {
                    theme::DARK_SQUARE
                };
                let cell_rect = egui::Rect::from_min_size(
                    rect.min + egui::vec2(col as f32 * cell, row as f32 * cell),
                    egui::vec2(cell, cell),
                );
                if let Some(m) = last_move
                    && (m.get_source() == square || m.get_dest() == square)
                {
                    color = blend(color, Color32::from_rgba_unmultiplied(214, 164, 95, 80));
                }
                if selected == Some(square) {
                    color = blend(color, Color32::from_rgba_unmultiplied(240, 196, 110, 130));
                }
                if checked_king == Some(square) {
                    color = blend(color, Color32::from_rgba_unmultiplied(220, 80, 70, 130));
                }
                painter.rect_filled(cell_rect, 0.0, color);

                if let Some(from) = selected
                    && legal_moves
                        .iter()
                        .any(|m| m.get_source() == from && m.get_dest() == square)
                {
                    if board.piece_on(square).is_some() {
                        painter.circle_stroke(
                            cell_rect.center(),
                            cell * 0.43,
                            Stroke::new(cell * 0.07, Color32::from_black_alpha(90)),
                        );
                    } else {
                        painter.circle_filled(
                            cell_rect.center(),
                            cell * 0.13,
                            Color32::from_black_alpha(80),
                        );
                    }
                }

                if let Some(piece) = board.piece_on(square) {
                    let piece_color = board.color_on(square).unwrap();
                    let filename = Self::piece_filename(piece, piece_color);
                    let hide_source = dragging && selected == Some(square);
                    if !hide_source && let Some(texture) = self.textures.get(filename) {
                        Self::draw_tilted_piece(
                            painter,
                            texture,
                            cell_rect.shrink(cell * 0.06),
                            egui::Vec2::ZERO,
                        );
                    }
                }

                let coord_color = if light {
                    theme::DARK_SQUARE
                } else {
                    theme::LIGHT_SQUARE
                };
                if row == 7 {
                    painter.text(
                        cell_rect.right_bottom() - egui::vec2(4.0, 3.0),
                        egui::Align2::RIGHT_BOTTOM,
                        (b'a' + col as u8) as char,
                        egui::FontId::proportional(cell * 0.17),
                        coord_color,
                    );
                }
                if col == 0 {
                    painter.text(
                        cell_rect.left_top() + egui::vec2(4.0, 3.0),
                        egui::Align2::LEFT_TOP,
                        (8 - row).to_string(),
                        egui::FontId::proportional(cell * 0.17),
                        coord_color,
                    );
                }
            }
        }

        if self.show_best_arrow
            && self.analysis_enabled
            && let Some(evaluation) = self.current_evaluation()
            && let Some(&best) = evaluation.pv.first()
            && legal_moves.contains(&best)
        {
            let from = Self::square_center(rect, best.get_source());
            let to = Self::square_center(rect, best.get_dest());
            draw_arrow(
                painter,
                from,
                to,
                cell * 0.13,
                Color32::from_rgba_unmultiplied(190, 139, 91, 220),
            );
        }

        if dragging
            && let (Some(square), Some(pos)) = (selected, pointer_pos)
            && let Some(piece) = board.piece_on(square)
        {
            let piece_color = board.color_on(square).unwrap();
            let filename = Self::piece_filename(piece, piece_color);
            if let Some(texture) = self.textures.get(filename) {
                let floating =
                    egui::Rect::from_center_size(pos, egui::vec2(cell * 0.95, cell * 0.95));
                Self::draw_tilted_piece(painter, texture, floating, self.tilt);
            }
        }

        if interactive {
            if response.drag_started()
                && let Some(pos) = pointer_pos
                && let Some(square) = Self::square_from_pos(rect, pos)
                && board.color_on(square) == Some(Color::White)
            {
                self.selected = Some(square);
                self.last_pointer_pos = Some(pos);
            }
            if response.drag_stopped() {
                if let Some(pos) = pointer_pos {
                    if let Some(square) = Self::square_from_pos(rect, pos) {
                        self.handle_square(square);
                    } else {
                        self.selected = None;
                    }
                }
                self.last_pointer_pos = None;
            }
            if response.clicked()
                && let Some(pos) = response.interact_pointer_pos()
                && let Some(square) = Self::square_from_pos(rect, pos)
            {
                self.handle_square(square);
            }
        } else if response.clicked() {
            self.message = self.status_text();
        }
    }

    fn square_center(rect: egui::Rect, square: Square) -> egui::Pos2 {
        let cell = rect.width() / 8.0;
        let col = square.get_file().to_index() as f32;
        let row = (7 - square.get_rank().to_index()) as f32;
        rect.min + egui::vec2((col + 0.5) * cell, (row + 0.5) * cell)
    }
}

impl eframe::App for Woodpush {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_workers();
        if self.engine_thinking || self.analysis_pending.is_some() {
            ctx.request_repaint_after(Duration::from_millis(50));
        }

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(theme::BG)
                    .inner_margin(egui::Margin::same(24)),
            )
            .show(ctx, |ui| {
                self.draw_header(ui);
                ui.add_space(18.0);
                let available = ui.available_size();
                let right_width = if available.x > 1150.0 { 360.0 } else { 330.0 };
                let eval_width = 16.0;
                let gap = 24.0;
                let board_size = (available.x - right_width - gap - eval_width - 12.0)
                    .clamp(340.0, 620.0)
                    .min(available.y - 150.0)
                    .max(340.0);
                let history_height = (available.y - 560.0).clamp(100.0, 180.0);

                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(board_size + eval_width + 12.0);
                        self.player_bar(ui, board_size + eval_width + 12.0, Color::Black);
                        ui.add_space(6.0);
                        ui.horizontal_top(|ui| {
                            self.eval_bar(ui, eval_width, board_size);
                            ui.add_space(8.0);
                            self.draw_board(ui, board_size);
                        });
                        ui.add_space(6.0);
                        self.player_bar(ui, board_size + eval_width + 12.0, Color::White);
                        ui.add_space(8.0);
                        self.draw_status(ui);
                    });
                    ui.add_space(gap);
                    ui.vertical(|ui| {
                        ui.set_width(right_width);
                        self.analysis_panel(ui, history_height);
                        ui.add_space(12.0);
                        self.settings_panel(ui);
                    });
                });
            });
    }
}

impl Woodpush {
    fn draw_header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            egui::Frame::new()
                .fill(theme::WALNUT)
                .corner_radius(CornerRadius::same(10))
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new("W")
                            .size(24.0)
                            .strong()
                            .color(Color32::from_rgb(28, 22, 17)),
                    );
                });
            ui.vertical(|ui| {
                ui.label(
                    egui::RichText::new("Woodpush")
                        .size(28.0)
                        .strong()
                        .color(theme::TEXT),
                );
                muted(ui, "Шахматы · Анализ · Stockfish");
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if accent_button(ui, "Новая партия").clicked() {
                    self.new_game();
                }
                ui.add_space(8.0);
                pill(ui, "Локальная партия", theme::CARD, theme::MUTED);
            });
        });
    }

    fn player_bar(&mut self, ui: &mut egui::Ui, width: f32, color: Color) {
        ui.allocate_ui_with_layout(
            egui::vec2(width, 40.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                let (name, detail) = if color == Color::White {
                    ("Вы", "Белые")
                } else {
                    ("Stockfish", self.difficulty.label())
                };
                let dot = if color == Color::White {
                    theme::LIGHT_SQUARE
                } else {
                    Color32::from_rgb(70, 73, 78)
                };
                painter_dot(ui, dot);
                ui.label(egui::RichText::new(name).strong().size(16.0));
                muted(ui, detail);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if color == Color::Black && self.engine_thinking {
                        ui.spinner();
                        muted(ui, "думает…");
                    } else if self.game.live_board().side_to_move() == color
                        && self.game.live_board().status() == BoardStatus::Ongoing
                    {
                        pill(ui, "Ход", theme::WALNUT_SOFT, theme::WALNUT);
                    }
                });
            },
        );
    }

    fn eval_bar(&self, ui: &mut egui::Ui, width: f32, height: f32) {
        let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), Sense::hover());
        let fraction = self
            .current_score()
            .map(|s| s.white_fraction())
            .unwrap_or(0.5);
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(6), Color32::from_rgb(58, 61, 66));
        let white_height = height * fraction;
        let white_rect = egui::Rect::from_min_max(
            egui::pos2(rect.left(), rect.bottom() - white_height),
            rect.right_bottom(),
        );
        painter.rect_filled(white_rect, CornerRadius::same(6), theme::LIGHT_SQUARE);
        let text = self
            .current_score()
            .map(|s| s.short_text())
            .unwrap_or_else(|| "…".into());
        response.on_hover_text(format!(
            "Оценка с точки зрения белых: {text}\nЭто не вероятность победы."
        ));
    }

    fn draw_status(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            if self.engine_thinking {
                ui.spinner();
            }
            ui.label(egui::RichText::new(self.status_text()).color(theme::TEXT));
            if !self.game.is_live() && ui.button("К партии").clicked() {
                self.game.go_live();
                self.last_auto_scroll = None;
                self.request_analysis();
            }
            if self.opponent_error.is_some()
                && self.game.live_board().side_to_move() == Color::Black
                && self.game.live_board().status() == BoardStatus::Ongoing
                && !self.engine_thinking
                && accent_button(ui, "Повторить ход").clicked()
            {
                self.start_opponent();
            }
        });
        if self.opponent_error.is_some() || !self.message.is_empty() {
            muted(ui, self.message.clone());
        }
    }

    fn analysis_panel(&mut self, ui: &mut egui::Ui, history_height: f32) {
        ui.set_min_width(ui.available_width());
        card(ui, |ui| {
            ui.horizontal(|ui| {
                heading(ui, "Анализ партии");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let response = ui.checkbox(&mut self.analysis_enabled, "Вкл");
                    if response.changed() {
                        self.request_analysis();
                    }
                });
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                muted(ui, "Глубина:");
                let mut changed = false;
                if ui
                    .selectable_label(self.analysis_speed == AnalysisSpeed::Fast, "0.4 с")
                    .clicked()
                {
                    self.analysis_speed = AnalysisSpeed::Fast;
                    changed = true;
                }
                if ui
                    .selectable_label(self.analysis_speed == AnalysisSpeed::Deep, "1.2 с")
                    .clicked()
                {
                    self.analysis_speed = AnalysisSpeed::Deep;
                    changed = true;
                }
                if changed {
                    self.evaluations.remove(&self.game.view());
                    self.request_analysis();
                }
            });
            ui.add_space(8.0);
            self.eval_summary(ui);
            ui.add_space(8.0);
            ui.separator();
            ui.add_space(6.0);
            self.move_history(ui, history_height);
            ui.add_space(8.0);
            self.navigation(ui);
        });
    }

    fn eval_summary(&mut self, ui: &mut egui::Ui) {
        let board = self.game.displayed_board();
        let score_text = self
            .current_score()
            .map(|s| s.short_text())
            .unwrap_or_else(|| "…".into());
        let score_color = match self.current_score() {
            Some(Score::Centipawns(cp)) if cp.abs() < 20 => theme::GOOD,
            _ => theme::TEXT,
        };
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(score_text)
                    .monospace()
                    .size(32.0)
                    .strong()
                    .color(score_color),
            );
            ui.vertical(|ui| {
                ui.label(
                    egui::RichText::new(advantage_text(board, self.current_score()))
                        .size(13.0)
                        .color(theme::TEXT),
                );
                if let Some(evaluation) = self.current_evaluation() {
                    muted(ui, format!("Stockfish · глубина {}", evaluation.depth));
                } else if self.analysis_pending.is_some() {
                    muted(ui, "Оценка позиции…");
                } else if !self.analysis_enabled {
                    muted(ui, "Анализ выключен");
                }
            });
        });
        if let Some(error) = &self.analysis_error {
            ui.label(egui::RichText::new(error).size(12.0).color(theme::WARN));
            if ui.button("Повторить анализ").clicked() {
                self.request_analysis();
            }
        }
        ui.horizontal(|ui| {
            muted(ui, "Лучшее продолжение:");
            let line = self
                .current_evaluation()
                .map(|e| san_line(&board, &e.pv, 4).join("  "))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "—".into());
            ui.label(
                egui::RichText::new(line)
                    .monospace()
                    .size(13.0)
                    .color(theme::WALNUT),
            );
        });
        let response = ui.checkbox(&mut self.show_best_arrow, "Стрелка лучшего хода на доске");
        if response.changed() {
            ui.ctx().request_repaint();
        }
    }

    fn move_history(&mut self, ui: &mut egui::Ui, height: f32) {
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(30.0, 20.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    muted(ui, "№");
                },
            );
            ui.allocate_ui_with_layout(
                egui::vec2(112.0, 20.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    muted(ui, "Белые");
                },
            );
            ui.allocate_ui_with_layout(
                egui::vec2(112.0, 20.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    muted(ui, "Чёрные");
                },
            );
        });
        let moves_len = self.game.moves().len();
        egui::ScrollArea::vertical()
            .id_salt("move_history")
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if moves_len == 0 {
                    ui.add_space(12.0);
                    muted(ui, "Сделайте первый ход — оценка появится здесь.");
                } else {
                    let rows = moves_len.div_ceil(2);
                    for row in 0..rows {
                        ui.horizontal(|ui| {
                            ui.allocate_ui_with_layout(
                                egui::vec2(30.0, 46.0),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    muted(ui, format!("{}.", row + 1));
                                },
                            );
                            let white_ply = row * 2 + 1;
                            let black_ply = row * 2 + 2;
                            self.move_cell(ui, Some(white_ply), 112.0);
                            if black_ply <= moves_len {
                                self.move_cell(ui, Some(black_ply), 112.0);
                            } else {
                                self.move_cell(ui, None, 112.0);
                            }
                        });
                        ui.add_space(4.0);
                    }
                }
                if self.game.is_live() && self.last_auto_scroll != Some(self.game.view()) {
                    ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
                    self.last_auto_scroll = Some(self.game.view());
                }
            });
    }

    fn move_cell(&mut self, ui: &mut egui::Ui, ply: Option<usize>, width: f32) {
        let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 46.0), Sense::click());
        let painter = ui.painter();
        let selected = ply == Some(self.game.view());
        let fill = if selected {
            theme::WALNUT_SOFT
        } else {
            theme::CARD
        };
        let stroke = if selected {
            Stroke::new(1.0_f32, theme::WALNUT)
        } else {
            Stroke::new(1.0_f32, theme::BORDER)
        };
        painter.rect_filled(rect, CornerRadius::same(7), fill);
        painter.rect_stroke(
            rect,
            CornerRadius::same(7),
            stroke,
            egui::StrokeKind::Inside,
        );
        if let Some(ply) = ply {
            let record = self.game.moves()[ply - 1].clone();
            let score = self
                .evaluations
                .get(&ply)
                .map(|e| e.score.short_text())
                .unwrap_or_else(|| "…".into());
            painter.text(
                rect.left_top() + egui::vec2(8.0, 6.0),
                egui::Align2::LEFT_TOP,
                &record.san,
                egui::FontId::proportional(15.0),
                theme::TEXT,
            );
            painter.text(
                rect.left_bottom() + egui::vec2(8.0, -6.0),
                egui::Align2::LEFT_BOTTOM,
                score,
                egui::FontId::monospace(11.0),
                theme::MUTED,
            );
            if response.clicked() {
                self.navigate_to(ply);
            }
            response.on_hover_text(format!("Показать позицию после {}", record.san));
        } else {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "—",
                egui::FontId::proportional(14.0),
                theme::MUTED,
            );
        }
    }

    fn navigation(&mut self, ui: &mut egui::Ui) {
        let view = self.game.view();
        let len = self.game.moves().len();
        ui.horizontal(|ui| {
            if ui
                .add_enabled(view > 0, egui::Button::new("«"))
                .on_hover_text("Начальная позиция")
                .clicked()
            {
                self.navigate_to(0);
            }
            if ui
                .add_enabled(view > 0, egui::Button::new("‹"))
                .on_hover_text("Предыдущий ход")
                .clicked()
            {
                self.navigate_to(view - 1);
            }
            if ui
                .add_enabled(view < len, egui::Button::new("›"))
                .on_hover_text("Следующий ход")
                .clicked()
            {
                self.navigate_to(view + 1);
            }
            if ui
                .add_enabled(view < len, egui::Button::new("»"))
                .on_hover_text("Текущая позиция")
                .clicked()
            {
                self.navigate_to(len);
            }
            if !self.game.is_live() && accent_button(ui, "К партии").clicked() {
                self.navigate_to(len);
            }
        });
        // Keyboard navigation is convenient while reviewing a game.
        let (left, right, home, end) = ui.input(|i| {
            (
                i.key_pressed(egui::Key::ArrowLeft),
                i.key_pressed(egui::Key::ArrowRight),
                i.key_pressed(egui::Key::Home),
                i.key_pressed(egui::Key::End),
            )
        });
        if home {
            self.navigate_to(0);
        }
        if end {
            self.navigate_to(len);
        }
        if left && view > 0 {
            self.navigate_to(view - 1);
        }
        if right && view < len {
            self.navigate_to(view + 1);
        }
    }

    fn settings_panel(&mut self, ui: &mut egui::Ui) {
        ui.set_min_width(ui.available_width());
        card(ui, |ui| {
            heading(ui, "Соперник");
            muted(ui, "Stockfish · уровень сложности");
            ui.add_space(8.0);
            let mut new_difficulty = None;
            egui::Grid::new("difficulty_grid")
                .num_columns(2)
                .spacing([8.0, 8.0])
                .show(ui, |ui| {
                    for (index, difficulty) in Difficulty::ALL.iter().enumerate() {
                        let selected = self.difficulty == *difficulty;
                        let button =
                            egui::Button::new(egui::RichText::new(difficulty.label()).strong())
                                .fill(if selected {
                                    theme::WALNUT_SOFT
                                } else {
                                    theme::CARD
                                })
                                .stroke(if selected {
                                    Stroke::new(1.0_f32, theme::WALNUT)
                                } else {
                                    Stroke::new(1.0_f32, theme::BORDER)
                                })
                                .min_size(egui::vec2(140.0, 36.0));
                        if ui.add(button).clicked() {
                            new_difficulty = Some(*difficulty);
                        }
                        if index % 2 == 1 {
                            ui.end_row();
                        }
                    }
                });
            if let Some(difficulty) = new_difficulty
                && difficulty != self.difficulty
            {
                self.difficulty = difficulty;
                self.message = format!("Сложность: {}", difficulty.label());
                self.start_opponent();
            }
            muted(
                ui,
                format!(
                    "Skill {}/20 · {} мс на ход",
                    self.difficulty.skill_level(),
                    self.difficulty.movetime_ms()
                ),
            );
            ui.add_space(6.0);
            egui::CollapsingHeader::new("Движок")
                .default_open(false)
                .show(ui, |ui| {
                    muted(ui, self.engine_path.display().to_string());
                    muted(ui, "Переопределить путь: WOODPUSH_ENGINE_PATH");
                });
        });
    }
}

fn blend(base: Color32, overlay: Color32) -> Color32 {
    let a = overlay.a() as f32 / 255.0;
    Color32::from_rgb(
        (base.r() as f32 * (1.0 - a) + overlay.r() as f32 * a) as u8,
        (base.g() as f32 * (1.0 - a) + overlay.g() as f32 * a) as u8,
        (base.b() as f32 * (1.0 - a) + overlay.b() as f32 * a) as u8,
    )
}

fn painter_dot(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 6.0, color);
}

fn draw_arrow(
    painter: &egui::Painter,
    from: egui::Pos2,
    to: egui::Pos2,
    width: f32,
    color: Color32,
) {
    let delta = to - from;
    let length = delta.length();
    if length < 1.0 {
        return;
    }
    let dir = delta / length;
    let head_length = width * 2.4;
    let shaft_end = to - dir * head_length;
    painter.line_segment([from, shaft_end], Stroke::new(width, color));
    let perp = egui::vec2(-dir.y, dir.x);
    let points = vec![
        to,
        shaft_end + perp * width * 1.1,
        shaft_end - perp * width * 1.1,
    ];
    painter.add(egui::epaint::PathShape::convex_polygon(
        points,
        color,
        Stroke::NONE,
    ));
}

fn advantage_text(board: Board, score: Option<Score>) -> String {
    match board.status() {
        BoardStatus::Checkmate => {
            if opposite(board.side_to_move()) == Color::White {
                "Мат · победа белых".into()
            } else {
                "Мат · победа чёрных".into()
            }
        }
        BoardStatus::Stalemate => "Пат · ничья".into(),
        BoardStatus::Ongoing => match score {
            None => "Ожидание оценки".into(),
            Some(Score::Mate(n)) => {
                let side = if n >= 0 { "белых" } else { "чёрных" };
                if n == 0 {
                    "Мат".into()
                } else {
                    format!("Мат в {} · {}", n.abs(), side)
                }
            }
            Some(Score::Centipawns(cp)) => {
                let abs = cp.abs();
                let side = if cp >= 0 {
                    "белых"
                } else {
                    "чёрных"
                };
                if abs < 20 {
                    "Равная позиция".into()
                } else if abs < 80 {
                    format!("Небольшое преимущество {}", side)
                } else if abs < 200 {
                    format!("Преимущество {}", side)
                } else {
                    format!("Решающее преимущество {}", side)
                }
            }
        },
    }
}

pub fn run() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 860.0])
            .with_min_inner_size([980.0, 760.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Woodpush",
        options,
        Box::new(|cc| Ok(Box::new(Woodpush::new(cc)))),
    )
}
