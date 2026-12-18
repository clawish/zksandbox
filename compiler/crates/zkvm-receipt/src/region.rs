//! Normative bound input-region layout (`spec/zksandbox.md` §3.5):
//! `u64be(len artifact) || artifact || u64be(len input) || input || seed[32] ||
//!  u64be(step_limit) || u64be(run_memory_limit) || u64be(max_cycles)`.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegionError {
    Truncated(&'static str),
    TrailingBytes,
    SizeOverflow,
}

impl fmt::Display for RegionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RegionError::Truncated(what) => write!(f, "truncated input region at {what}"),
            RegionError::TrailingBytes => f.write_str("trailing bytes after input region"),
            RegionError::SizeOverflow => f.write_str("input region length overflows usize"),
        }
    }
}

impl std::error::Error for RegionError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputRegion {
    pub artifact: Vec<u8>,
    pub input: Vec<u8>,
    pub seed: [u8; 32],
    pub step_limit: u64,
    pub run_memory_limit: u64,
    pub max_cycles: u64,
}

fn read_u64be(region: &[u8], pos: &mut usize, what: &'static str) -> Result<u64, RegionError> {
    let end = pos.checked_add(8).ok_or(RegionError::SizeOverflow)?;
    if end > region.len() {
        return Err(RegionError::Truncated(what));
    }
    let mut b = [0u8; 8];
    b.copy_from_slice(&region[*pos..end]);
    *pos = end;
    Ok(u64::from_be_bytes(b))
}

fn read_bytes<'a>(
    region: &'a [u8],
    pos: &mut usize,
    len: u64,
    what: &'static str,
) -> Result<&'a [u8], RegionError> {
    let remaining = (region.len() - *pos) as u64;
    if len > remaining {
        return Err(RegionError::Truncated(what));
    }
    let len = usize::try_from(len).map_err(|_| RegionError::SizeOverflow)?;
    let out = &region[*pos..*pos + len];
    *pos += len;
    Ok(out)
}

impl InputRegion {
    pub fn parse(region: &[u8]) -> Result<Self, RegionError> {
        let mut pos = 0usize;
        let artifact_len = read_u64be(region, &mut pos, "artifact_len")?;
        let artifact = read_bytes(region, &mut pos, artifact_len, "artifact")?.to_vec();
        let input_len = read_u64be(region, &mut pos, "input_len")?;
        let input = read_bytes(region, &mut pos, input_len, "input")?.to_vec();
        let end = pos.checked_add(32).ok_or(RegionError::SizeOverflow)?;
        if end > region.len() {
            return Err(RegionError::Truncated("seed"));
        }
        let mut seed = [0u8; 32];
        seed.copy_from_slice(&region[pos..end]);
        pos = end;
        let step_limit = read_u64be(region, &mut pos, "step_limit")?;
        let run_memory_limit = read_u64be(region, &mut pos, "run_memory_limit")?;
        let max_cycles = read_u64be(region, &mut pos, "max_cycles")?;
        if pos != region.len() {
            return Err(RegionError::TrailingBytes);
        }
        Ok(InputRegion {
            artifact,
            input,
            seed,
            step_limit,
            run_memory_limit,
            max_cycles,
        })
    }

    pub fn build(&self) -> Result<Vec<u8>, RegionError> {
        let total = 8usize
            .checked_add(self.artifact.len())
            .and_then(|n| n.checked_add(8))
            .and_then(|n| n.checked_add(self.input.len()))
            .and_then(|n| n.checked_add(32))
            .and_then(|n| n.checked_add(24))
            .ok_or(RegionError::SizeOverflow)?;
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(&(self.artifact.len() as u64).to_be_bytes());
        out.extend_from_slice(&self.artifact);
        out.extend_from_slice(&(self.input.len() as u64).to_be_bytes());
        out.extend_from_slice(&self.input);
        out.extend_from_slice(&self.seed);
        out.extend_from_slice(&self.step_limit.to_be_bytes());
        out.extend_from_slice(&self.run_memory_limit.to_be_bytes());
        out.extend_from_slice(&self.max_cycles.to_be_bytes());
        Ok(out)
    }
}
