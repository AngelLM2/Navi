//! What is written in the picture of a window, when the window itself does not tell: the photo of a letter, a
//! document that was scanned. Windows reads it, on this computer.

use std::ops::Range;

use image::imageops::{FilterType, resize};
use uiautomation::UIElement;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;

use super::{Area, Page, Place};
use crate::Shot;
use crate::windows as system;

/// With fewer words than this, it is not a text.
const FEWEST_WORDS: usize = 4;

type Word = (String, Area);

pub(super) struct Picture {
    window: isize,
    /// Where the window was when the picture was taken.
    corner: (i32, i32),
    paragraphs: Vec<Vec<Word>>,
    at: usize,
}

impl Picture {
    /// Nothing if no text is seen in it, or if this Windows does not read pictures. `page`: only what is in
    /// this part of it, and not the bars of a browser.
    pub(super) fn open(window: isize, page: Option<Area>, from: Option<&str>) -> Option<Self> {
        let inside = system::area_of(window)?;
        let mut lines = words_in(&system::picture_of(system::handle(window)).ok()?).ok()?;
        for line in &mut lines {
            line.retain(|(_, area)| {
                let (x, y) = area.middle();
                page.is_none_or(|page| page.holds(x, y, 0))
            });
        }
        let paragraphs = paragraphs_of(lines);
        if paragraphs.iter().map(Vec::len).sum::<usize>() < FEWEST_WORDS {
            return None;
        }
        let mut picture = Self { window, corner: (inside.left, inside.top), paragraphs, at: 0 };
        if let Some(from) = from.map(str::to_lowercase) {
            picture.at = picture.paragraphs.iter().position(|words| said(words).to_lowercase().contains(&from))?;
        }
        Some(picture)
    }
}

impl Page for Picture {
    fn text(&mut self) -> Result<String, String> {
        let is_open = system::is_open(self.window);
        if is_open { Ok(said(&self.paragraphs[self.at])) } else { Err(super::windows::CLOSED.to_owned()) }
    }

    fn sample(&mut self) -> String {
        self.paragraphs[self.at..].iter().map(|words| said(words)).collect::<Vec<_>>().join(" ")
    }

    fn go(&mut self, forward: bool) -> Result<bool, String> {
        let to = if forward { self.at.checked_add(1) } else { self.at.checked_sub(1) };
        let to = to.filter(|to| *to < self.paragraphs.len());
        self.at = to.unwrap_or(self.at);
        Ok(to.is_some())
    }

    fn place(&mut self, letters: &Range<usize>) -> Option<Place> {
        let view = system::area_of(self.window)?;
        let (across, down) = (view.left - self.corner.0, view.top - self.corner.1);
        let mut end = 0;
        let mut areas = Vec::new();
        for (word, area) in &self.paragraphs[self.at] {
            let start = end;
            // And the blank after it.
            end += word.chars().count() + 1;
            if start < letters.end && letters.start < end - 1 {
                areas.push(Area {
                    left: area.left + across,
                    top: area.top + down,
                    right: area.right + across,
                    bottom: area.bottom + down,
                });
            }
        }
        let lines = super::windows::lines_of(&areas);
        let covered = lines.first().is_some_and(|line| !system::shows(self.window, line.middle()));
        Some(Place { lines, view, above: 0, below: 0, covered })
    }

    fn scroll(&mut self, _down: i32) -> bool {
        false
    }

    fn is_settled(&mut self) -> bool {
        true
    }

    fn bring(&mut self, _letters: &Range<usize>, _time: usize) -> bool {
        false
    }
}

fn said(words: &[Word]) -> String {
    words.iter().map(|(word, _)| word.as_str()).collect::<Vec<_>>().join(" ")
}

/// The words Windows sees, line by line, and where they are on the screen.
fn words_in(shot: &Shot) -> windows::core::Result<Vec<Vec<Word>>> {
    let engine = OcrEngine::TryCreateFromUserProfileLanguages()?;
    let gray = image::imageops::grayscale(&shot.image);
    let (wide, high) = gray.dimensions();
    // The letters of a screen are small for it: twice as large it makes fewer mistakes.
    let times = if wide.max(high) * 2 <= OcrEngine::MaxImageDimension()? { 2 } else { 1 };
    let gray = if times == 1 { gray } else { resize(&gray, wide * times, high * times, FilterType::CatmullRom) };
    let writer = DataWriter::new()?;
    writer.WriteBytes(gray.as_raw())?;
    let side = |pixels: u32| i32::try_from(pixels).unwrap_or(i32::MAX);
    let (wide, high) = (side(gray.width()), side(gray.height()));
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(&writer.DetachBuffer()?, BitmapPixelFormat::Gray8, wide, high)?;
    let read = engine.RecognizeAsync(&bitmap)?.join()?;
    let mut lines = Vec::new();
    for line in read.Lines()? {
        let mut words = Vec::new();
        for word in line.Words()? {
            let place = word.BoundingRect()?;
            let on_screen = |at: f32, corner: i32| corner + (at / times as f32).round() as i32;
            let area = Area {
                left: on_screen(place.X, shot.left),
                top: on_screen(place.Y, shot.top),
                right: on_screen(place.X + place.Width, shot.left),
                bottom: on_screen(place.Y + place.Height, shot.top),
            };
            words.push((word.Text()?.to_string_lossy(), area));
        }
        if !words.is_empty() {
            lines.push(words);
        }
    }
    Ok(lines)
}

/// Lines close together, of the same size and one under the other, are said as one.
fn paragraphs_of(lines: Vec<Vec<Word>>) -> Vec<Vec<Word>> {
    let around = |words: &[Word]| {
        words.iter().map(|(_, area)| *area).reduce(|all, area| Area {
            left: all.left.min(area.left),
            top: all.top.min(area.top),
            right: all.right.max(area.right),
            bottom: all.bottom.max(area.bottom),
        })
    };
    let mut paragraphs: Vec<Vec<Word>> = Vec::new();
    let mut last: Option<Area> = None;
    for line in lines {
        let Some(area) = around(&line) else { continue };
        let goes_on = last.is_some_and(|last| {
            let (high, before) = (area.height().max(1), last.height().max(1));
            let gap = area.top - last.bottom;
            let is_same_size = high * 10 < before * 15 && before * 10 < high * 15;
            is_same_size && (-high / 2..high * 9 / 10).contains(&gap) && (area.left - last.left).abs() < 6 * high
        });
        last = Some(area);
        match paragraphs.last_mut() {
            Some(paragraph) if goes_on => paragraph.extend(line),
            _ => paragraphs.push(line),
        }
    }
    paragraphs
}

/// Is this something people write, and not only the name of a button?
pub(super) fn is_content(thing: &UIElement) -> bool {
    use uiautomation::types::ControlType::{DataItem, Edit, ListItem, Text, TreeItem};
    thing.get_cached_control_type().is_ok_and(|kind| [DataItem, Edit, ListItem, Text, TreeItem].contains(&kind))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_together_are_one_paragraph() {
        let line = |text: &str, left: i32, top: i32, high: i32| -> Vec<Word> {
            let mut at = left;
            text.split(' ')
                .map(|word| {
                    let wide = 10 * i32::try_from(word.len()).expect("a word");
                    at += wide + 10;
                    (word.to_owned(), Area { left: at - wide - 10, top, right: at - 10, bottom: top + high })
                })
                .collect()
        };
        let read = paragraphs_of(vec![
            line("AVISO IMPORTANTE", 40, 20, 40),
            line("A conta vence no dia", 40, 90, 20),
            line("dez deste mês.", 40, 116, 20),
            line("Pague no banco.", 40, 180, 20),
            line("Outra coluna", 700, 90, 20),
        ]);
        let said: Vec<String> = read.iter().map(|words| said(words)).collect();
        assert_eq!(
            said,
            ["AVISO IMPORTANTE", "A conta vence no dia dez deste mês.", "Pague no banco.", "Outra coluna"]
        );
    }
}
