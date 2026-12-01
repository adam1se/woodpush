use chess::{Board, BoardStatus, ChessMove, Color, File, MoveGen, Piece, Rank, Square};

pub fn opposite(color: Color) -> Color {
    match color {
        Color::White => Color::Black,
        Color::Black => Color::White,
    }
}

#[derive(Clone, Debug)]
pub struct MoveRecord {
    pub chess_move: ChessMove,
    pub san: String,
}

#[derive(Clone, Debug)]
pub struct Game {
    positions: Vec<Board>,
    moves: Vec<MoveRecord>,
    view: usize,
}

impl Default for Game {
    fn default() -> Self {
        Self {
            positions: vec![Board::default()],
            moves: Vec::new(),
            view: 0,
        }
    }
}

impl Game {
    pub fn live_board(&self) -> Board {
        *self.positions.last().expect("game always has a position")
    }

    pub fn displayed_board(&self) -> Board {
        self.positions[self.view]
    }

    pub fn position(&self, ply: usize) -> Option<Board> {
        self.positions.get(ply).copied()
    }

    pub fn moves(&self) -> &[MoveRecord] {
        &self.moves
    }

    pub fn view(&self) -> usize {
        self.view
    }

    pub fn is_live(&self) -> bool {
        self.view == self.moves.len()
    }

    pub fn push_move(&mut self, chess_move: ChessMove) -> bool {
        let board = self.live_board();
        if board.status() != BoardStatus::Ongoing
            || !MoveGen::new_legal(&board).any(|m| m == chess_move)
        {
            return false;
        }
        let san = san_for_move(&board, chess_move);
        let was_live = self.is_live();
        self.positions.push(board.make_move_new(chess_move));
        self.moves.push(MoveRecord { chess_move, san });
        if was_live {
            self.view = self.moves.len();
        }
        true
    }

    pub fn navigate(&mut self, index: usize) {
        self.view = index.min(self.moves.len());
    }

    pub fn go_live(&mut self) {
        self.view = self.moves.len();
    }
}

/// Standard algebraic notation, including disambiguation, castling,
/// en passant, promotion, check and checkmate.
pub fn san_for_move(board: &Board, chess_move: ChessMove) -> String {
    let from = chess_move.get_source();
    let to = chess_move.get_dest();
    let piece = board.piece_on(from).expect("legal move has a source piece");
    let next = board.make_move_new(chess_move);
    let mut san = String::new();

    let castling = piece == Piece::King
        && (from == Square::E1 || from == Square::E8)
        && (to == Square::G1 || to == Square::C1 || to == Square::G8 || to == Square::C8);

    if castling {
        san.push_str(if to.get_file() == File::G {
            "O-O"
        } else {
            "O-O-O"
        });
    } else {
        let capture = board.piece_on(to).is_some()
            || (piece == Piece::Pawn && from.get_file() != to.get_file());
        if piece != Piece::Pawn {
            san.push(piece_letter(piece));
            let alternatives: Vec<ChessMove> = MoveGen::new_legal(board)
                .filter(|m| {
                    m.get_dest() == to
                        && m.get_source() != from
                        && board.piece_on(m.get_source()) == Some(piece)
                })
                .collect();
            if !alternatives.is_empty() {
                let same_file = alternatives
                    .iter()
                    .any(|m| m.get_source().get_file() == from.get_file());
                let same_rank = alternatives
                    .iter()
                    .any(|m| m.get_source().get_rank() == from.get_rank());
                if !same_file {
                    san.push(file_letter(from.get_file()));
                } else if !same_rank {
                    san.push(rank_letter(from.get_rank()));
                } else {
                    san.push(file_letter(from.get_file()));
                    san.push(rank_letter(from.get_rank()));
                }
            }
        } else if capture {
            san.push(file_letter(from.get_file()));
        }
        if capture {
            san.push('x');
        }
        san.push_str(&to.to_string());
        if let Some(promotion) = chess_move.get_promotion() {
            san.push('=');
            san.push(piece_letter(promotion));
        }
    }

    if next.status() == BoardStatus::Checkmate {
        san.push('#');
    } else if next.checkers().popcnt() > 0 {
        san.push('+');
    }
    san
}

pub fn san_line(board: &Board, moves: &[ChessMove], limit: usize) -> Vec<String> {
    let mut current = *board;
    let mut result = Vec::new();
    for &m in moves.iter().take(limit) {
        if current.status() != BoardStatus::Ongoing
            || !MoveGen::new_legal(&current).any(|legal| legal == m)
        {
            break;
        }
        result.push(san_for_move(&current, m));
        current = current.make_move_new(m);
    }
    result
}

fn piece_letter(piece: Piece) -> char {
    match piece {
        Piece::King => 'K',
        Piece::Queen => 'Q',
        Piece::Rook => 'R',
        Piece::Bishop => 'B',
        Piece::Knight => 'N',
        Piece::Pawn => 'P',
    }
}

fn file_letter(file: File) -> char {
    (b'a' + file.to_index() as u8) as char
}

fn rank_letter(rank: Rank) -> char {
    (b'1' + rank.to_index() as u8) as char
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    fn mv(s: &str) -> ChessMove {
        ChessMove::from_str(s).unwrap()
    }

    #[test]
    fn opening_san_and_navigation() {
        let mut game = Game::default();
        assert!(game.push_move(mv("e2e4")));
        assert!(game.push_move(mv("e7e5")));
        assert!(game.push_move(mv("g1f3")));
        assert_eq!(game.moves()[0].san, "e4");
        assert_eq!(game.moves()[2].san, "Nf3");
        game.navigate(1);
        assert_eq!(game.displayed_board().side_to_move(), Color::Black);
        assert!(!game.is_live());
        assert!(game.push_move(mv("b8c6")));
        assert_eq!(
            game.view(),
            1,
            "browsing must not jump to the live position"
        );
        game.go_live();
        assert_eq!(game.moves().len(), 4);
    }

    #[test]
    fn illegal_moves_are_rejected() {
        let mut game = Game::default();
        assert!(!game.push_move(mv("e1e5")));
        assert_eq!(game.moves().len(), 0);
    }

    #[test]
    fn castling_and_checkmate_san() {
        let mut game = Game::default();
        for m in ["e2e4", "e7e5", "g1f3", "b8c6", "f1c4", "f8c5"] {
            assert!(game.push_move(mv(m)));
        }
        assert!(game.push_move(mv("e1g1")));
        assert_eq!(game.moves().last().unwrap().san, "O-O");

        let mut mate = Game::default();
        for m in ["f2f3", "e7e5", "g2g4", "d8h4"] {
            assert!(mate.push_move(mv(m)));
        }
        assert_eq!(mate.moves().last().unwrap().san, "Qh4#");
        assert_eq!(mate.live_board().status(), BoardStatus::Checkmate);
    }

    #[test]
    fn promotion_disambiguation_and_en_passant() {
        let board = Board::from_str("4k3/P7/8/8/8/8/8/4K3 w - - 0 1").unwrap();
        assert_eq!(san_for_move(&board, mv("a7a8q")), "a8=Q+");

        let board = Board::from_str("4k3/8/8/3N1N2/8/8/8/4K3 w - - 0 1").unwrap();
        assert_eq!(san_for_move(&board, mv("d5e7")), "Nde7");

        let board = Board::from_str("4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 2").unwrap();
        assert_eq!(san_for_move(&board, mv("e5d6")), "exd6");
    }
}
