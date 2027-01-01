/// The floor seen from above. The first cell is the one at `origin`, x grows along a row.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Map {
    pub width: u16,
    pub height: u16,
    /// The corner with the least x and y, in metres.
    pub origin: [f32; 2],
    /// The side of a cell, in metres.
    pub cell: f32,
    /// Each cell's colour as RGB 5-6-5; 0 is nothing seen there.
    pub cells: Vec<u16>,
}

const HEAD: usize = 16;

impl Map {
    /// A cell's colour. What was seen is never quite black, which means unknown.
    pub fn color([r, g, b]: [u8; 3]) -> u16 {
        ((r as u16 >> 3) << 11 | (g as u16 >> 2) << 5 | b as u16 >> 3).max(0x0020)
    }

    pub fn rgb(cell: u16) -> [u8; 3] {
        let (r, g, b) = (cell >> 11, cell >> 5 & 63, cell & 31);
        [(r << 3 | r >> 2) as u8, (g << 2 | g >> 4) as u8, (b << 3 | b >> 2) as u8]
    }

    pub fn bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(HEAD + 2 * self.cells.len());
        for side in [self.width, self.height] { out.extend_from_slice(&side.to_le_bytes()); }
        for value in [self.origin[0], self.origin[1], self.cell] { out.extend_from_slice(&value.to_le_bytes()); }
        for cell in &self.cells { out.extend_from_slice(&cell.to_le_bytes()); }
        out
    }

    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let (head, cells) = bytes.split_first_chunk::<HEAD>()?;
        let side = |at: usize| u16::from_le_bytes([head[at], head[at + 1]]);
        let value = |at: usize| f32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
        let map = Self {
            width: side(0), height: side(2), origin: [value(4), value(8)], cell: value(12),
            cells: cells.chunks_exact(2).map(|cell| u16::from_le_bytes([cell[0], cell[1]])).collect(),
        };
        let is_whole = cells.len() == 2 * map.width as usize * map.height as usize;
        let is_placed = map.origin.iter().all(|at| at.is_finite()) && map.cell.is_finite() && map.cell > 0.0;
        (is_whole && is_placed).then_some(map)
    }

    /// How far the map reaches, in metres.
    pub fn size(&self) -> [f32; 2] { [self.width as f32 * self.cell, self.height as f32 * self.cell] }
}
