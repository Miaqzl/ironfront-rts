use glam::Vec2;

/// Zero-allocation-per-frame flat Spatial Hash Grid using counting-sort / prefix-sum.
/// Enables O(1) cell lookup and sub-millisecond radius queries for 10,000+ units.
#[derive(Debug, Clone)]
pub struct SpatialHashGrid {
    cell_size: f32,
    inv_cell_size: f32,
    cols: usize,
    rows: usize,
    cell_counts: Vec<u32>,
    cell_offsets: Vec<u32>,
    cell_cursors: Vec<u32>,
    entries: Vec<u32>,
}

impl SpatialHashGrid {
    pub fn new(world_width: f32, world_height: f32, cell_size: f32) -> Self {
        let cols = (world_width / cell_size).ceil().max(1.0) as usize;
        let rows = (world_height / cell_size).ceil().max(1.0) as usize;
        let total_cells = cols * rows;
        Self {
            cell_size,
            inv_cell_size: 1.0 / cell_size,
            cols,
            rows,
            cell_counts: vec![0; total_cells],
            cell_offsets: vec![0; total_cells + 1],
            cell_cursors: vec![0; total_cells],
            entries: Vec::with_capacity(16_384),
        }
    }

    #[inline]
    fn cell_index(&self, pos: Vec2) -> usize {
        let cx = (pos.x * self.inv_cell_size)
            .floor()
            .clamp(0.0, (self.cols - 1) as f32) as usize;
        let cy = (pos.y * self.inv_cell_size)
            .floor()
            .clamp(0.0, (self.rows - 1) as f32) as usize;
        cy * self.cols + cx
    }

    /// Rebuild grid from dense arrays of `(index, pos)` for active entities.
    pub fn rebuild<'a, I>(&mut self, items: I)
    where
        I: IntoIterator<Item = (u32, Vec2)> + Clone,
    {
        self.cell_counts.fill(0);

        let mut total = 0u32;
        for (_, pos) in items.clone() {
            let c = self.cell_index(pos);
            self.cell_counts[c] += 1;
            total += 1;
        }

        let mut sum = 0u32;
        for (i, &count) in self.cell_counts.iter().enumerate() {
            self.cell_offsets[i] = sum;
            self.cell_cursors[i] = sum;
            sum += count;
        }
        self.cell_offsets[self.cell_counts.len()] = sum;

        self.entries.resize(total as usize, 0);
        for (id, pos) in items {
            let c = self.cell_index(pos);
            let dst = self.cell_cursors[c] as usize;
            self.entries[dst] = id;
            self.cell_cursors[c] += 1;
        }
    }

    /// Iterate over all entity indices in cells overlapping `[pos - radius, pos + radius]`.
    #[inline]
    pub fn query_radius(&self, pos: Vec2, radius: f32, mut f: impl FnMut(u32)) {
        let min_x = ((pos.x - radius) * self.inv_cell_size)
            .floor()
            .clamp(0.0, (self.cols - 1) as f32) as usize;
        let max_x = ((pos.x + radius) * self.inv_cell_size)
            .floor()
            .clamp(0.0, (self.cols - 1) as f32) as usize;
        let min_y = ((pos.y - radius) * self.inv_cell_size)
            .floor()
            .clamp(0.0, (self.rows - 1) as f32) as usize;
        let max_y = ((pos.y + radius) * self.inv_cell_size)
            .floor()
            .clamp(0.0, (self.rows - 1) as f32) as usize;

        for cy in min_y..=max_y {
            let row_base = cy * self.cols;
            for cx in min_x..=max_x {
                let c = row_base + cx;
                let start = self.cell_offsets[c] as usize;
                let end = self.cell_offsets[c + 1] as usize;
                for &id in &self.entries[start..end] {
                    f(id);
                }
            }
        }
    }

    #[inline]
    pub fn cell_size(&self) -> f32 {
        self.cell_size
    }
}
