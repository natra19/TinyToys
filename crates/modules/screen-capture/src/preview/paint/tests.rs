use tt_core::capture::names::Stamp;
use tt_win::text_raster::GdiText;

use super::*;
use crate::shot::{Place, Shot};

/// Every pixel says where it is: blue the column, green and red the row.
fn numbered(width: u32, height: u32) -> Shot {
    let mut bgra = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            bgra.extend_from_slice(&[x as u8, y as u8, (y >> 8) as u8, 255]);
        }
    }
    let picture = Picture::new(width, height, bgra).expect("size matches");
    let place = Place {
        work: Rect::default(),
        dpi: 96,
    };
    let stamp = Stamp {
        year: 2026,
        month: 12,
        day: 29,
        hour: 14,
        minute: 20,
        second: 5,
    };
    Shot::new(picture, stamp, place).expect("a picture")
}

fn scene(shot: &Shot) -> Scene<'_> {
    Scene {
        base: &shot.base,
        document: &shot.document,
        draft: None,
    }
}

#[test]
fn at_full_size_the_visible_part_is_the_picture_itself() {
    let shot = numbered(700, 3000);
    let mut view = View::new((700, 3000), (400, 300), 0);
    view.set_zoom(1.0, (0, 0));
    view.scroll_to(250, 1000);
    let mut tiles = Tiles::default();
    let mut text = TextCache::new(Box::new(GdiText));
    let painted = tiles
        .paint(scene(&shot), &view, &mut text)
        .expect("painted");
    assert_eq!(painted.len(), 400 * 300 * 4);
    for (x, y) in [(0u32, 0u32), (399, 0), (6, 27), (399, 299)] {
        let at = ((y * 400 + x) * 4) as usize;
        let row = 1000 + y;
        assert_eq!(
            painted[at..at + 3],
            [(250 + x) as u8, row as u8, (row >> 8) as u8],
            "at {x}, {y}"
        );
    }
}

#[test]
fn a_long_picture_keeps_few_tiles() {
    let shot = numbered(640, 30_000);
    let mut view = View::new((640, 30_000), (640, 600), 0);
    let mut tiles = Tiles::default();
    let mut text = TextCache::new(Box::new(GdiText));
    let mut most = 0;
    for _ in 0..80 {
        tiles
            .paint(scene(&shot), &view, &mut text)
            .expect("painted");
        most = most.max(tiles.bytes());
        view.page(1);
    }
    assert!(most <= CACHE_BYTES + 8 * 256 * 256 * 4, "{most} bytes kept");
    assert!(view.scroll.1 > 29_000);
}

#[test]
fn zooming_drops_the_old_tiles() {
    let shot = numbered(640, 2000);
    let mut view = View::new((640, 2000), (640, 600), 0);
    let mut tiles = Tiles::default();
    let mut text = TextCache::new(Box::new(GdiText));
    tiles
        .paint(scene(&shot), &view, &mut text)
        .expect("painted");
    view.set_zoom(0.1, (0, 0));
    let small = tiles
        .paint(scene(&shot), &view, &mut text)
        .expect("painted");
    assert_eq!(small.len(), 64 * 200 * 4);
    assert_eq!(tiles.bytes(), 64 * 200 * 4);
}

/// Times of painting while paging through a 1920 by 30,000 picture. Run it optimised.
#[test]
#[ignore = "a measurement"]
fn time_paging_through_a_long_picture() {
    let shot = numbered(1920, 30_000);
    let mut text = TextCache::new(Box::new(GdiText));
    for zoom in [0.1, 0.35, 1.0] {
        let mut view = View::new((1920, 30_000), (900, 600), 0);
        view.set_zoom(zoom, (0, 0));
        let mut tiles = Tiles::default();
        let (mut worst, mut most, mut steps) = (std::time::Duration::ZERO, 0, 0);
        loop {
            let started = std::time::Instant::now();
            tiles
                .paint(scene(&shot), &view, &mut text)
                .expect("painted");
            worst = worst.max(started.elapsed());
            most = most.max(tiles.bytes());
            steps += 1;
            let before = view.scroll;
            view.scroll_by(0, 120);
            if view.scroll == before {
                break;
            }
        }
        println!("zoom {zoom}: {steps} paints, worst {worst:?}, most kept {most} bytes");
    }
}
