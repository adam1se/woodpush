use chess::{Board, ChessMove, Color, Piece, Square};
use std::{
    io::{BufRead, BufReader, BufWriter, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Stdio},
    str::FromStr,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Difficulty {
    Easy,
    Medium,
    Hard,
    Expert,
}

impl Difficulty {
    pub const ALL: [Difficulty; 4] = [
        Difficulty::Easy,
        Difficulty::Medium,
        Difficulty::Hard,
        Difficulty::Expert,
    ];

    pub fn skill_level(self) -> u32 {
        match self {
            Self::Easy => 5,
            Self::Medium => 10,
            Self::Hard => 15,
            Self::Expert => 20,
        }
    }

    pub fn movetime_ms(self) -> u64 {
        match self {
            Self::Easy => 300,
            Self::Medium => 600,
            Self::Hard => 1200,
            Self::Expert => 2500,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Easy => "Лёгкий",
            Self::Medium => "Средний",
            Self::Hard => "Сильный",
            Self::Expert => "Эксперт",
        }
    }
}

/// Signed from White's point of view: positive favors White.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Score {
    Centipawns(i32),
    /// Positive = White mates, negative = Black mates. The absolute value is
    /// the distance in moves reported by UCI. Zero is a terminal mate.
    Mate(i32),
}

impl Score {
    pub fn normalize_for_white(self, side: Color) -> Self {
        if side == Color::White {
            return self;
        }
        match self {
            Self::Centipawns(cp) => Self::Centipawns(-cp),
            Self::Mate(n) => Self::Mate(-n),
        }
    }

    pub fn white_fraction(self) -> f32 {
        match self {
            // A visualization only, never presented as a win probability.
            Self::Centipawns(cp) => 0.5 + 0.5 * (cp as f32 / 400.0).tanh(),
            Self::Mate(n) => match n.cmp(&0) {
                std::cmp::Ordering::Greater => 0.98,
                std::cmp::Ordering::Less => 0.02,
                std::cmp::Ordering::Equal => 0.5,
            },
        }
    }

    pub fn short_text(self) -> String {
        match self {
            Self::Centipawns(cp) => format!("{:+.1}", cp as f32 / 100.0),
            Self::Mate(0) => "Мат".to_string(),
            Self::Mate(n) => format!("{}M{}", if n > 0 { "+" } else { "−" }, n.abs()),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Evaluation {
    pub ply: usize,
    pub fen: String,
    pub score: Score,
    pub depth: u32,
    pub pv: Vec<ChessMove>,
}

pub struct SearchReply {
    pub best_move: Option<ChessMove>,
    pub score: Option<Score>,
    pub depth: u32,
    pub pv: Vec<ChessMove>,
}

/// Owns one UCI process. A reader thread makes protocol waits bounded, and
/// Drop always reaps the child so canceled searches cannot leave engines running.
struct UciEngine {
    child: Child,
    stdin: BufWriter<ChildStdin>,
    lines: Receiver<String>,
}

impl UciEngine {
    fn new(path: &Path, skill: u32) -> Result<Self, String> {
        let mut child = std::process::Command::new(path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Не удалось запустить движок «{}»: {e}", path.display()))?;
        let stdin = child.stdin.take().ok_or("Нет stdin у движка")?;
        let stdout = child.stdout.take().ok_or("Нет stdout у движка")?;
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines() {
                match line {
                    Ok(line) => {
                        if tx.send(line).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        });
        let mut engine = Self {
            child,
            stdin: BufWriter::new(stdin),
            lines: rx,
        };
        engine.send("uci")?;
        engine.wait_for("uciok", Duration::from_secs(8))?;
        engine.send(&format!("setoption name Skill Level value {skill}"))?;
        engine.send("setoption name Hash value 64")?;
        engine.send("setoption name Threads value 1")?;
        engine.send("isready")?;
        engine.wait_for("readyok", Duration::from_secs(8))?;
        Ok(engine)
    }

    fn send(&mut self, command: &str) -> Result<(), String> {
        writeln!(self.stdin, "{command}").map_err(|e| e.to_string())?;
        self.stdin.flush().map_err(|e| e.to_string())
    }

    fn wait_for(&self, token: &str, timeout: Duration) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(format!("Движок не ответил «{token}» вовремя"));
            }
            match self
                .lines
                .recv_timeout(remaining.min(Duration::from_millis(100)))
            {
                Ok(line) if line.trim() == token => return Ok(()),
                Ok(_) => {}
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err("Движок завершился во время инициализации".into());
                }
            }
        }
    }

    fn search(
        &mut self,
        board: &Board,
        movetime_ms: u64,
        cancel: &AtomicBool,
    ) -> Result<SearchReply, String> {
        self.send(&format!("position fen {board}"))?;
        self.send(&format!("go movetime {movetime_ms}"))?;
        let deadline = Instant::now() + Duration::from_millis(movetime_ms + 10_000);
        let mut score = None;
        let mut depth = 0;
        let mut pv = Vec::new();
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err("Поиск отменён".into());
            }
            if Instant::now() >= deadline {
                return Err("Движок не вернул bestmove вовремя".into());
            }
            match self.lines.recv_timeout(Duration::from_millis(50)) {
                Ok(line) => {
                    let parts: Vec<&str> = line.split_whitespace().collect();
                    if parts.first() == Some(&"info") {
                        if let Some(value) = parse_info_score(&parts) {
                            score = Some(value.normalize_for_white(board.side_to_move()));
                        }
                        if let Some(value) = parse_info_depth(&parts) {
                            depth = value;
                        }
                        if let Some(index) = parts.iter().position(|p| *p == "pv") {
                            pv = parts[index + 1..]
                                .iter()
                                .filter_map(|s| parse_uci_move(s))
                                .collect();
                        }
                    } else if parts.first() == Some(&"bestmove") {
                        let best_move = parts.get(1).and_then(|s| parse_uci_move(s));
                        return Ok(SearchReply {
                            best_move,
                            score,
                            depth,
                            pv,
                        });
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err("Движок завершился во время поиска".into());
                }
            }
        }
    }
}

impl Drop for UciEngine {
    fn drop(&mut self) {
        let _ = self.send("quit");
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn parse_uci_move(text: &str) -> Option<ChessMove> {
    if !text.is_ascii() || (text.len() != 4 && text.len() != 5) {
        return None;
    }
    let from = Square::from_str(&text[0..2]).ok()?;
    let to = Square::from_str(&text[2..4]).ok()?;
    let promotion = match text.as_bytes().get(4) {
        None => None,
        Some(b'q') => Some(Piece::Queen),
        Some(b'r') => Some(Piece::Rook),
        Some(b'b') => Some(Piece::Bishop),
        Some(b'n') => Some(Piece::Knight),
        Some(_) => return None,
    };
    Some(ChessMove::new(from, to, promotion))
}

fn parse_info_score(parts: &[&str]) -> Option<Score> {
    let index = parts.iter().position(|p| *p == "score")?;
    let kind = *parts.get(index + 1)?;
    let value: i32 = parts.get(index + 2)?.parse().ok()?;
    match kind {
        "cp" => Some(Score::Centipawns(value)),
        "mate" => Some(Score::Mate(value)),
        _ => None,
    }
}

fn parse_info_depth(parts: &[&str]) -> Option<u32> {
    let index = parts.iter().position(|p| *p == "depth")?;
    parts.get(index + 1)?.parse().ok()
}

#[derive(Clone)]
pub struct CancelHandle(Arc<AtomicBool>);

impl CancelHandle {
    pub fn new() -> Self {
        Self(Arc::new(AtomicBool::new(false)))
    }
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
    fn flag(&self) -> Arc<AtomicBool> {
        self.0.clone()
    }
}

pub struct MoveResult {
    pub id: u64,
    pub result: Result<ChessMove, String>,
}

pub fn spawn_move_request(
    path: PathBuf,
    board: Board,
    difficulty: Difficulty,
    id: u64,
    cancel: CancelHandle,
) -> Receiver<MoveResult> {
    let (tx, rx) = mpsc::channel();
    let flag = cancel.flag();
    thread::spawn(move || {
        let result = UciEngine::new(&path, difficulty.skill_level())
            .and_then(|mut engine| engine.search(&board, difficulty.movetime_ms(), &flag))
            .and_then(|reply| reply.best_move.ok_or_else(|| "Движок не вернул ход".into()));
        let _ = tx.send(MoveResult { id, result });
    });
    rx
}

pub struct AnalysisJob {
    pub ply: usize,
    pub board: Board,
    pub movetime_ms: u64,
    pub cancel: CancelHandle,
}

pub enum AnalysisReply {
    Ok(Evaluation),
    Err { ply: usize, message: String },
}

/// A single long-lived full-strength engine, separate from the opponent.
/// Rapid navigation coalesces queued requests to the newest position.
pub struct AnalysisService {
    jobs: Sender<AnalysisJob>,
    pub results: Receiver<AnalysisReply>,
}

impl AnalysisService {
    pub fn new(path: PathBuf) -> Self {
        let (job_tx, job_rx) = mpsc::channel::<AnalysisJob>();
        let (result_tx, results) = mpsc::channel();
        thread::spawn(move || {
            let mut engine: Option<UciEngine> = None;
            while let Ok(mut job) = job_rx.recv() {
                while let Ok(newer) = job_rx.try_recv() {
                    job.cancel.cancel();
                    job = newer;
                }
                if job.cancel.0.load(Ordering::Relaxed) {
                    continue;
                }
                if engine.is_none() {
                    match UciEngine::new(&path, 20) {
                        Ok(created) => engine = Some(created),
                        Err(message) => {
                            let _ = result_tx.send(AnalysisReply::Err {
                                ply: job.ply,
                                message,
                            });
                            continue;
                        }
                    }
                }
                let reply =
                    engine
                        .as_mut()
                        .unwrap()
                        .search(&job.board, job.movetime_ms, &job.cancel.0);
                match reply {
                    Ok(reply) => match reply.score {
                        Some(score) => {
                            let _ = result_tx.send(AnalysisReply::Ok(Evaluation {
                                ply: job.ply,
                                fen: job.board.to_string(),
                                score,
                                depth: reply.depth,
                                pv: reply.pv,
                            }));
                        }
                        None => {
                            let _ = result_tx.send(AnalysisReply::Err {
                                ply: job.ply,
                                message: "Движок не вернул оценку позиции".into(),
                            });
                        }
                    },
                    Err(message) => {
                        // A canceled or broken process is never reused.
                        engine = None;
                        if !job.cancel.0.load(Ordering::Relaxed) {
                            let _ = result_tx.send(AnalysisReply::Err {
                                ply: job.ply,
                                message,
                            });
                        }
                    }
                }
            }
        });
        Self {
            jobs: job_tx,
            results,
        }
    }

    pub fn submit(&self, job: AnalysisJob) {
        let _ = self.jobs.send(job);
    }
}

/// Prefer an explicit override, then binaries beside the executable or in the
/// project root. This works both with `cargo run` and installed releases.
pub fn default_engine_path() -> PathBuf {
    let bundled = if cfg!(windows) {
        "stockfish-windows-x86-64-universal.exe"
    } else if cfg!(target_os = "linux") {
        "stockfish-linux-x86-64-universal"
    } else {
        "stockfish"
    };
    if let Ok(path) = std::env::var("WOODPUSH_ENGINE_PATH")
        && !path.trim().is_empty()
    {
        return PathBuf::from(path);
    }
    let mut roots = Vec::new();
    if let Ok(dir) = std::env::current_dir() {
        roots.push(dir);
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        for ancestor in dir.ancestors().take(5) {
            roots.push(ancestor.to_path_buf());
        }
    }
    for root in roots {
        let candidate = root.join(bundled);
        if candidate.is_file() {
            return candidate;
        }
    }
    PathBuf::from(bundled)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scores_are_white_relative() {
        assert_eq!(
            Score::Centipawns(75).normalize_for_white(Color::Black),
            Score::Centipawns(-75)
        );
        assert_eq!(
            Score::Mate(3).normalize_for_white(Color::Black),
            Score::Mate(-3)
        );
        assert!(Score::Centipawns(100).white_fraction() > 0.5);
        assert!(Score::Centipawns(-100).white_fraction() < 0.5);
    }

    #[test]
    fn parses_uci_info_and_moves() {
        let parts: Vec<&str> = "info depth 18 seldepth 24 score cp -35 nodes 1234 pv e2e4 e7e5"
            .split_whitespace()
            .collect();
        assert_eq!(parse_info_score(&parts), Some(Score::Centipawns(-35)));
        assert_eq!(parse_info_depth(&parts), Some(18));
        let mate: Vec<&str> = "info depth 9 score mate 2".split_whitespace().collect();
        assert_eq!(parse_info_score(&mate), Some(Score::Mate(2)));
        assert_eq!(
            parse_uci_move("a7a8q"),
            Some(ChessMove::new(Square::A7, Square::A8, Some(Piece::Queen)))
        );
        assert_eq!(parse_uci_move("0000"), None);
        assert_eq!(parse_uci_move("e2e4x"), None);
    }
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    use chess::MoveGen;

    #[test]
    #[ignore = "requires the bundled Stockfish binary"]
    fn analysis_service_returns_white_relative_score() {
        let path = default_engine_path();
        assert!(path.is_file(), "missing engine: {}", path.display());
        let service = AnalysisService::new(path);
        service.submit(AnalysisJob {
            ply: 0,
            board: Board::default(),
            movetime_ms: 300,
            cancel: CancelHandle::new(),
        });
        match service.results.recv_timeout(Duration::from_secs(10)) {
            Ok(AnalysisReply::Ok(eval)) => {
                assert_eq!(eval.ply, 0);
                assert!(eval.depth > 0);
                assert!(!eval.pv.is_empty());
            }
            Ok(AnalysisReply::Err { message, .. }) => panic!("analysis failed: {message}"),
            Err(e) => panic!("no analysis result: {e}"),
        }
    }

    #[test]
    #[ignore = "requires the bundled Stockfish binary"]
    fn opponent_request_returns_legal_move() {
        let path = default_engine_path();
        assert!(path.is_file(), "missing engine: {}", path.display());
        let board = Board::default();
        let rx = spawn_move_request(path, board, Difficulty::Easy, 1, CancelHandle::new());
        let result = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(result.id, 1);
        let chess_move = result.result.unwrap();
        assert!(MoveGen::new_legal(&board).any(|m| m == chess_move));
    }
}
