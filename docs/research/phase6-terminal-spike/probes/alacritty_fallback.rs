use alacritty_terminal::grid::{Dimensions, Grid};
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::Cell;
use alacritty_terminal::term::test::TermSize;
use alacritty_terminal::term::{Config, Term};
use alacritty_terminal::vte::ansi::Processor;
use alacritty_terminal::event::VoidListener;

fn feed(term: &mut Term<VoidListener>, bytes: &[u8]) {
    let mut parser: Processor = Processor::new();
    parser.advance(term, bytes);
}

fn screen_rows(grid: &Grid<Cell>) -> Vec<String> {
    (0..grid.screen_lines())
        .map(|row| {
            (0..grid.columns())
                .map(|col| grid[Line(row as i32)][Column(col)].c)
                .collect()
        })
        .collect()
}

fn cursor(grid: &Grid<Cell>) -> (i32, usize, bool) {
    (
        grid.cursor.point.line.0,
        grid.cursor.point.column.0,
        grid.cursor.input_needs_wrap,
    )
}

fn assert_screen(
    label: &str,
    grid: &Grid<Cell>,
    expected_text: &str,
    expected_cursor: (i32, usize, bool),
) {
    let text = screen_rows(grid).join("\n");
    assert!(text.contains(expected_text), "{label}: missing {expected_text:?} in {text:?}");
    assert_eq!(cursor(grid), expected_cursor, "{label}: cursor mismatch");
    println!("{label}: text={expected_text:?}, cursor={expected_cursor:?}");
}

fn both_screens() {
    let size = TermSize::new(20, 5);
    let mut term = Term::new(Config::default(), &size, VoidListener);
    feed(
        &mut term,
        b"\x1b[2;3HPRIMARY\x1b[4;5H\x1b[?1049h\x1b[1;2HALT\x1b[5;7H",
    );

    assert!(term.mode().contains(alacritty_terminal::term::TermMode::ALT_SCREEN));
    assert_screen("alt-active/alternate", term.grid(), "ALT", (4, 6, false));
    assert_screen("alt-active/primary", term.inactive_grid(), "PRIMARY", (3, 4, false));

    let primary_before = screen_rows(term.inactive_grid());
    let primary_cursor_before = cursor(term.inactive_grid());
    let _ = term.inactive_grid();
    assert_eq!(screen_rows(term.inactive_grid()), primary_before, "read-only accessor changed rows");
    assert_eq!(cursor(term.inactive_grid()), primary_cursor_before, "read-only accessor changed cursor");

    feed(&mut term, b"\x1b[?1049l");
    assert!(!term.mode().contains(alacritty_terminal::term::TermMode::ALT_SCREEN));
    assert_screen("primary-active/primary", term.grid(), "PRIMARY", (3, 4, false));
    assert_screen("primary-active/alternate", term.inactive_grid(), "ALT", (4, 6, false));
    println!("both-screens: PASS (read-only inactive-grid accessor; independent cursors)");
}

fn resize() {
    let mut term = Term::new(Config::default(), &TermSize::new(80, 24), VoidListener);
    feed(&mut term, b"\x1b[2;3HPRIMARY\x1b[?1049h\x1b[1;2HALT\x1b[?1049l");
    for (cols, row_count) in [(132, 40), (40, 10), (80, 24), (20, 5), (500, 200), (80, 24)] {
        term.resize(TermSize::new(cols, row_count));
        assert_eq!(term.grid().columns(), cols);
        assert_eq!(term.grid().screen_lines(), row_count);
        assert_eq!(term.inactive_grid().columns(), cols);
        assert_eq!(term.inactive_grid().screen_lines(), row_count);
        assert!(screen_rows(term.grid()).join("\n").contains("PRIMARY"));
        assert!(screen_rows(term.inactive_grid()).join("\n").contains("ALT"));
        println!("resize: {cols}x{row_count} effective dimensions and both screens retained");
    }
    println!("resize: PASS (model probe; zero rejection belongs to daemon boundary)");
}

fn main() {
    both_screens();
    resize();
}
