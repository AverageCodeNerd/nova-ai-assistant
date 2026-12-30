//! The Spark logo, drawn from the shapes in design/logo-concepts/2-spark.svg.
//! Each character cell shows two pixels, one above the other.

use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};

use crate::theme;

pub const WIDTH: u16 = 26;
pub const HEIGHT: u16 = 13;

#[derive(Clone, Copy, PartialEq)]
enum Pixel {
    Empty,
    Letter,
    Star,
}

fn pixel(column: u16, row: u16) -> Pixel {
    // The artwork covers x 120..420 and y 70..400 of the SVG.
    let x = 120.0 + (f32::from(column) + 0.5) * 300.0 / f32::from(WIDTH);
    let y = 66.0 + (f32::from(row) + 0.5) * 336.0 / f32::from(HEIGHT * 2);

    // A four-pointed star with arms 58 long. Its centre is moved from (361, 128)
    // to the nearest corner between cells, so it comes out symmetrical.
    let (dx, dy) = ((x - 362.3).abs() / 58.0, (y - 130.6).abs() / 58.0);
    if dx.sqrt() + dy.sqrt() < 1.25 {
        return Pixel::Star;
    }
    if !(124.0..=400.0).contains(&y) {
        return Pixel::Empty;
    }
    let left = (120.0..182.0).contains(&x);
    let right = (330.0..392.0).contains(&x) && y >= 196.0;
    // The diagonal runs from (188, 124)-(330, 330) down to (182, 194)-(324, 400).
    let above = 124.0 + (x - 188.0) * 206.0 / 142.0;
    let below = 194.0 + (x - 182.0) * 206.0 / 142.0;
    let diagonal = (182.0..330.0).contains(&x) && y >= above && y <= below;
    if left || right || diagonal {
        Pixel::Letter
    } else {
        Pixel::Empty
    }
}

pub fn lines() -> Vec<Line<'static>> {
    let colour = |p: Pixel| match p {
        Pixel::Star => theme::star(),
        _ => Color::Reset,
    };
    (0..HEIGHT)
        .map(|row| {
            let cells = (0..WIDTH).map(|column| {
                let (top, bottom) = (pixel(column, row * 2), pixel(column, row * 2 + 1));
                match (top, bottom) {
                    (Pixel::Empty, Pixel::Empty) => Span::raw(" "),
                    (_, Pixel::Empty) => Span::styled("▀", Style::new().fg(colour(top))),
                    (Pixel::Empty, _) => Span::styled("▄", Style::new().fg(colour(bottom))),
                    // The two shapes never share a cell.
                    _ => Span::styled("█", Style::new().fg(colour(top))),
                }
            });
            Line::from(cells.collect::<Vec<_>>())
        })
        .collect()
}
