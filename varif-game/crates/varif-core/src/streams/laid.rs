//! Laying the surveyed streams into a chunk's ground, and the ponds they fill.

use super::*;

impl Laid {
    /// The water near a tile.
    pub(super) fn tile(&self, (lod, x, y): (u32, i32, i32), maps: &WorldMaps) -> Tile {
        let grid = self.survey.grid;
        let side = CHUNK_SIZE << lod;
        let lo = WorldCell::new(x * side, y * side);
        let hi = lo.offset(side - 1, side - 1);
        // The pixels a stream that comes near may run from.
        let per = grid.cells_per_pixel();
        let widest = WIDTHS[WIDTHS.len() - 1] / 2 + BANK + WIDEN;
        let pixel = |c: i32, offset: u32| c.div_euclid(per) - offset as i32;
        let around =
            |a: i32, b: i32, offset: u32, by: i32| pixel(a - by, offset)..=pixel(b + by, offset);
        let mut tile = Tile::default();
        let reach = widest + 3 * per;
        for py in around(lo.y, hi.y, grid.offset.1, reach) {
            for px in around(lo.x, hi.x, grid.offset.0, reach) {
                let Some(node) = self.survey.node(px, py) else {
                    continue;
                };
                let width = WIDTHS[usize::from(node.size)];
                if width == 0 || width * 2 < 1 << lod {
                    continue;
                }
                // It ends half way through the next pixel but one at most, and
                // strays no further than half a pixel.
                let square = grid.pixel_origin(px as u32, py as u32);
                let by = 2 * per + widest;
                if square.x - by > hi.x
                    || square.x + per + by < lo.x
                    || square.y - by > hi.y
                    || square.y + per + by < lo.y
                {
                    continue;
                }
                let course = match lod < STRAIGHT {
                    true => remember(&self.kept.courses, (px, py), || {
                        self.smooth((px, py), node, maps).into()
                    }),
                    false => self.course((px, py), node, false, maps).into(),
                };
                let count = course.len().saturating_sub(1);
                let ford = width <= FORDED
                    && derive(0, DOMAIN_GROUND, &[TAG_FORD, px as u64, py as u64])
                        .is_multiple_of(2);
                for (n, pair) in course.windows(2).enumerate() {
                    let by = (pair[0].width.max(pair[1].width) / 2).max(far_width(lod)) + BANK + 4;
                    let meets = |a: i32, b: i32, lo: i32, hi: i32| {
                        a.max(b) + by >= lo && a.min(b) - by <= hi
                    };
                    let (a, b) = (pair[0], pair[1]);
                    if meets(a.cell.x, b.cell.x, lo.x, hi.x)
                        && meets(a.cell.y, b.cell.y, lo.y, hi.y)
                    {
                        let shallow = a.width.max(b.width) <= WADED
                            || ford && (count / 3..count / 3 + 8).contains(&n);
                        tile.pieces.push(Piece { a, b, shallow });
                    }
                }
            }
        }
        if side <= 4 * REACHES[REACHES.len() - 1] {
            self.ponds_near(&mut tile, (lo, hi), side / CHUNK_SIZE, maps);
        }
        let near = |&(a, b): &(WorldCell, WorldCell)| {
            a.x <= hi.x && b.x >= lo.x && a.y <= hi.y && b.y >= lo.y
        };
        tile.towns = self.clear.towns.iter().copied().filter(near).collect();
        tile
    }

    /// The ponds that reach a tile, leaving out the smaller ones from far
    /// off: `grain` is the cells between two samples.
    pub(super) fn ponds_near(
        &self,
        tile: &mut Tile,
        (lo, hi): (WorldCell, WorldCell),
        grain: i32,
        maps: &WorldMaps,
    ) {
        let grid = self.survey.grid;
        let block = grid.cells_per_pixel() * BLOCK as i32;
        let far = REACHES[REACHES.len() - 1] + BANK;
        let blocks = |lo: i32, hi: i32, offset: u32, size: u32| {
            let shift = offset as i32 * grid.cells_per_pixel();
            let first = (lo - far - shift).div_euclid(block).max(0);
            let last = (hi + far - shift).div_euclid(block);
            first..=last.min(size.div_ceil(BLOCK) as i32 - 1)
        };
        for by in blocks(lo.y, hi.y, grid.offset.1, grid.height) {
            for bx in blocks(lo.x, hi.x, grid.offset.0, grid.width) {
                for &(place, grey) in &self.survey.blocks[self.survey.block(bx as u32, by as u32)] {
                    let Some(Lies::Pond { deep, reach }) = Node::from_grey(grey).map(|n| n.lies)
                    else {
                        continue;
                    };
                    let reach = REACHES[usize::from(reach)];
                    if reach <= 8 * grain {
                        continue;
                    }
                    let place = u32::from(place);
                    let (px, py) = (
                        bx as u32 * BLOCK + place % BLOCK,
                        by as u32 * BLOCK + place / BLOCK,
                    );
                    let corner = grid.pixel_origin(px, py);
                    let by = reach + grid.cells_per_pixel() + BANK;
                    let square = (corner.offset(-by, -by), corner.offset(by, by));
                    if square.0.x > hi.x
                        || square.1.x < lo.x
                        || square.0.y > hi.y
                        || square.1.y < lo.y
                    {
                        continue;
                    }
                    tile.ponds.extend(
                        self.pond((px, py), deep, reach, maps)
                            .filter(|pond| pond.reaches(lo, hi, BANK + 2)),
                    );
                }
            }
        }
    }

    pub(super) fn pond(
        &self,
        (px, py): (u32, u32),
        deep: i32,
        reach: i32,
        maps: &WorldMaps,
    ) -> Option<Arc<Pond>> {
        remember(&self.kept.ponds, (px, py), || {
            let seed = self.survey.seed;
            let (from, low) = low_point(seed, maps, &self.clear, (px as i32, py as i32));
            let level = low + deep;
            (!maps.water.wet(from, 0))
                .then(|| pond_shore(seed, maps, from, level, reach))
                .flatten()
                .map(|shore| Arc::new(Pond::new(level, shore)))
        })
    }

    /// The course of the stream through a pixel, rounded: from half way to the
    /// next pixel, through that one, and half way on from there. So whatever
    /// runs into a pixel leaves it by the same curve, and two streams that
    /// meet run together. One with nothing upstream begins at its source.
    pub(super) fn smooth(&self, (x, y): (i32, i32), node: Node, maps: &WorldMaps) -> Vec<Bend> {
        let on = |(x, y): (i32, i32), way: u8| {
            let (dx, dy) = WAYS[usize::from(way)];
            (x + dx, y + dy)
        };
        let fed = (0..8).any(|way| {
            let from = on((x, y), way);
            let above = self.survey.node(from.0, from.1);
            above.is_some_and(|n| n.size > 0 && on(from, n.way) == (x, y))
        });
        let mut line = self.course((x, y), node, true, maps);
        // Halves meet in the middle of a piece, so that they meet straight.
        let middle = |a: Bend, b: Bend| mix(a, b, 1, 2);
        let half = BENDS / 2;
        let whole = line.len() == BENDS + 1;
        if fed {
            if line.len() < half + 2 {
                return Vec::new();
            }
            let start = middle(line[half], line[half + 1]);
            line.splice(..=half, [start]);
        }
        let next = on((x, y), node.way);
        if let Some(after) = self
            .survey
            .node(next.0, next.1)
            .filter(|n| whole && n.size > 0)
        {
            let on = self.course(next, after, true, maps);
            line.extend(on.iter().take(half + 1).skip(1));
            if let (Some(&a), Some(&b)) = (on.get(half), on.get(half + 1)) {
                line.push(middle(a, b));
            }
        }
        // Cutting the corners off twice (Chaikin) leaves a curve.
        for _ in 0..2 {
            let (Some(&first), Some(&last)) = (line.first(), line.last()) else {
                break;
            };
            let cut = line
                .windows(2)
                .flat_map(|pair| [mix(pair[0], pair[1], 1, 4), mix(pair[0], pair[1], 3, 4)]);
            line = std::iter::once(first).chain(cut).chain([last]).collect();
        }
        line
    }

    /// The course of the stream from one pixel to the next: straight, or with
    /// its bends. It ends early where it meets water drawn by hand.
    pub(super) fn course(
        &self,
        (x, y): (i32, i32),
        node: Node,
        bends: bool,
        maps: &WorldMaps,
    ) -> Vec<Bend> {
        let survey = &self.survey;
        let place = |x: i32, y: i32| low_point(survey.seed, maps, &self.clear, (x, y));
        let level = |node: Node, low: i32| match node.lies {
            Lies::Below(cut) => low - cut,
            Lies::Pond { deep, .. } => low + deep,
        };
        let (from, low) = place(x, y);
        let width = WIDTHS[usize::from(node.size)];
        let start = Bend {
            cell: from,
            level: level(node, low),
            width,
        };
        if maps.water.wet(from, 0) {
            return Vec::new();
        }
        let (dx, dy) = WAYS[usize::from(node.way)];
        let (x, y) = (x + dx, y + dy);
        let grid = survey.grid;
        if x < 0 || y < 0 || x >= grid.width as i32 || y >= grid.height as i32 {
            return Vec::new();
        }
        let end = match survey.node(x, y) {
            Some(next) => {
                let (cell, low) = place(x, y);
                Bend {
                    cell,
                    level: level(next, low).min(start.level),
                    width: WIDTHS[usize::from(next.size)].max(width),
                }
            }
            // The sea, or a river or lake drawn by hand.
            None => {
                let half = grid.cells_per_pixel() / 2;
                let middle = grid.pixel_origin(x as u32, y as u32).offset(half, half);
                let (cell, level) = match maps.water.nearest(from, 4 * half) {
                    Some(mouth) => mouth,
                    None => {
                        let ground = natural_ground(survey.seed, middle, maps);
                        (middle, (ground.div_euclid(SUB) as i32 - 1).max(0))
                    }
                };
                Bend {
                    cell,
                    level: level.min(start.level),
                    width,
                }
            }
        };
        if !bends {
            return vec![start, end];
        }
        let mut course = vec![start];
        self.bend(start, end, HALVINGS, maps, &mut course);
        // The water falls with the ground, and never below where it is going.
        for n in 1..course.len() - 1 {
            let ground = natural_ground(survey.seed, course[n].cell, maps).div_euclid(SUB) as i32;
            let above = course[n - 1].level;
            course[n].level = (ground - 1).clamp(end.level, above);
        }
        if let Some(met) = course.iter().position(|bend| maps.water.wet(bend.cell, 0)) {
            course.truncate(met + 1);
        }
        course
    }

    /// Puts the bends between `a` and `b` after `course`, and `b` last.
    pub(super) fn bend(
        &self,
        a: Bend,
        b: Bend,
        halvings: u32,
        maps: &WorldMaps,
        course: &mut Vec<Bend>,
    ) {
        let (dx, dy) = (b.cell.x - a.cell.x, b.cell.y - a.cell.y);
        if halvings == 0 {
            course.push(b);
            return;
        }
        let level = (a.level + b.level) / 2;
        let wants = i64::from(level) * SUB + SUB;
        let middle = a.cell.offset(dx / 2, dy / 2);
        let cell = [0, -1, 1, -2, 2]
            .into_iter()
            .map(|n: i32| {
                let cell = middle.offset(-dy * n / 8, dx * n / 8);
                let ground = natural_ground(self.survey.seed, cell, maps);
                // Ground below the water would need a dam, and ground above
                // it a cutting.
                let mut cost = match ground - wants {
                    below if below < 0 => -2 * below,
                    above => above,
                };
                cost += self.clear.crossings(a.cell, cell) * 60 * SUB;
                cost += self.clear.crossings(cell, b.cell) * 60 * SUB;
                if self.clear.by_road(cell) {
                    cost += 20 * SUB;
                }
                if self.clear.in_town(cell) {
                    cost += 400 * SUB;
                }
                (cost, cell)
            })
            .min_by_key(|&(cost, _)| cost)
            .map(|(_, cell)| cell)
            .expect("five were tried");
        let half = Bend {
            cell,
            level,
            width: (a.width + b.width) / 2,
        };
        self.bend(a, half, halvings - 1, maps, course);
        self.bend(half, b, halvings - 1, maps, course);
    }
}

impl Pond {
    pub(super) fn new(level: i32, shore: Vec<(i32, i32)>) -> Pond {
        let xs = || shore.iter().map(|c| c.0);
        let ys = || shore.iter().map(|c| c.1);
        let corner = |x: Option<i32>, y: Option<i32>| {
            WorldCell::new(x.unwrap_or_default(), y.unwrap_or_default())
        };
        Pond {
            level,
            lo: corner(xs().min(), ys().min()),
            hi: corner(xs().max(), ys().max()),
            shore,
        }
    }

    /// Whether it comes within `by` of the cells from `lo` to `hi`.
    pub(super) fn reaches(&self, lo: WorldCell, hi: WorldCell, by: i32) -> bool {
        self.lo.x - by <= hi.x
            && self.hi.x + by >= lo.x
            && self.lo.y - by <= hi.y
            && self.hi.y + by >= lo.y
    }
}
