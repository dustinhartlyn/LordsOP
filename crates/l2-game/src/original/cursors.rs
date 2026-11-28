use super::{CREAM, GOLD, INK, RED};
use crate::cursor::RESOURCES;
use l2_formats::{cursors::Picture, Palette};

struct CursorGrid {
    w: i32,
    h: i32,
    pixels: Vec<u8>,
}

impl CursorGrid {
    fn new(w: i32, h: i32) -> Self {
        Self { w, h, pixels: vec![0; (w * h) as usize] }
    }
    fn dot(&mut self, x: i32, y: i32, c: u8) {
        if (0..self.w).contains(&x) && (0..self.h).contains(&y) {
            self.pixels[(y * self.w + x) as usize] = c;
        }
    }
    fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: u8) {
        let left = x.max(0);
        let right = (x + w).min(self.w);
        if left < right {
            for yy in y.max(0)..(y + h).min(self.h) {
                let row = yy * self.w;
                self.pixels[(row + left) as usize..(row + right) as usize].fill(c);
            }
        }
    }
    fn line(&mut self, mut x: i32, mut y: i32, bx: i32, by: i32, c: u8) {
        let dx = (bx - x).abs();
        let dy = -(by - y).abs();
        let sx = if x < bx { 1 } else { -1 };
        let sy = if y < by { 1 } else { -1 };
        let mut err = dx + dy;
        loop {
            self.dot(x, y, c);
            if (x, y) == (bx, by) { break; }
            let e = 2 * err;
            if e >= dy { err += dy; x += sx; }
            if e <= dx { err += dx; y += sy; }
        }
    }
    fn ellipse(&mut self, cx: i32, cy: i32, rx: i32, ry: i32, c: u8) {
        let (a, b) = (i64::from(rx).pow(2), i64::from(ry).pow(2));
        let mut dx = rx;
        for dy in 0..=ry {
            while dx > 0 && i64::from(dx).pow(2) * b + i64::from(dy).pow(2) * a > a * b {
                dx -= 1;
            }
            self.rect(cx - dx, cy + dy, dx * 2 + 1, 1, c);
            if dy != 0 { self.rect(cx - dx, cy - dy, dx * 2 + 1, 1, c); }
        }
    }
    fn poly(&mut self, points: &[(i32, i32)], c: u8) {
        let Some(top) = points.iter().map(|p| p.1).min() else { return };
        let bottom = points.iter().map(|p| p.1).max().unwrap();
        let mut crossings = Vec::with_capacity(points.len());
        for y in top.max(0)..bottom.min(self.h) {
            for (&(ax, ay), &(bx, by)) in points.iter().zip(points.iter().cycle().skip(1)) {
                if (ay > y) != (by > y) {
                    crossings.push(ax + (y - ay) * (bx - ax) / (by - ay));
                }
            }
            crossings.sort_unstable();
            for pair in crossings.chunks_exact(2) {
                self.rect(pair[0], y, pair[1] - pair[0] + 1, 1, c);
            }
            crossings.clear();
        }
        for (&(ax, ay), &(bx, by)) in points.iter().zip(points.iter().cycle().skip(1)) {
            self.line(ax, ay, bx, by, c);
        }
    }
}

pub(crate) fn pictures(palette: &Palette) -> Vec<Picture> {
    RESOURCES.into_iter().map(|id| {
        let mut image = CursorGrid::new(24, 24);
        let edge = INK;
        let bright = CREAM + 7;
        let brass = GOLD + 5;
        let hotspot = match id {
            102 | 103 => {
                let mark = if id == 103 { RED + 6 } else { bright };
                for (x, y, w, h) in [(10, 1, 5, 9), (10, 15, 5, 8), (1, 10, 9, 5), (15, 10, 8, 5)] {
                    image.rect(x, y, w, h, edge);
                    image.rect(x+1, y+1, w-2, h-2, mark);
                }
                if id == 103 { image.dot(12, 12, mark); }
                (12, 12)
            }
            104 => {
                image.ellipse(12, 12, 10, 10, edge);
                image.ellipse(12, 12, 8, 8, brass);
                image.ellipse(12, 12, 5, 5, edge);
                image.ellipse(12, 12, 3, 3, 0);
                image.line(6, 7, 10, 4, bright);
                (12, 12)
            }
            105 => {
                image.poly(&[(1,0),(1,20),(7,15),(11,22),(16,20),(12,13),(20,13)], edge);
                image.poly(&[(3,4),(3,16),(7,12),(12,20),(13,19),(9,11),(16,11)], bright);
                (1, 0)
            }
            110 => {
                image.ellipse(11, 11, 10, 10, edge);
                image.ellipse(11, 11, 8, 8, brass);
                image.line(8, 7, 14, 7, edge);
                image.line(14, 7, 14, 10, edge);
                image.line(14, 10, 11, 12, edge);
                image.rect(10, 12, 2, 2, edge);
                image.rect(10, 15, 2, 2, edge);
                (11, 11)
            }
            111 => {
                image.poly(&[(4,14),(5,9),(8,9),(8,2),(13,2),(13,8),(19,8),(21,13),(18,20),(16,22),(9,22)], edge);
                image.poly(&[(6,14),(7,11),(10,14),(10,4),(11,4),(11,10),(18,10),(19,13),(16,20),(10,20)], bright);
                image.line(13, 11, 13, 14, brass);
                image.line(16, 11, 16, 14, brass);
                (10, 2)
            }
            113 => {
                image.poly(&[(0,6),(6,1),(14,1),(20,5),(20,10),(10,5),(4,6)], edge);
                image.poly(&[(3,5),(8,2),(14,3),(18,6),(13,4),(7,4)], bright);
                image.poly(&[(15,5),(18,5),(9,22),(5,22)], edge);
                image.line(16, 7, 8, 20, brass);
                (0, 6)
            }
            _ => unreachable!("unknown pointer id"),
        };
        let rgba = image.pixels.into_iter().flat_map(|index| {
            let [r, g, b] = palette.rgb(index);
            [r, g, b, if index == 0 { 0 } else { 255 }]
        }).collect();
        Picture { id, width: 24, height: 24, hot_x: hotspot.0, hot_y: hotspot.1, rgba }
    }).collect()
}
