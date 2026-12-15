//! The weights file of the learned blend (`quality/src/fgquality/blend_weights.py` writes it) as float32 arrays.
//!
//! It checks the network shape the shaders are built for and does not run the network.

use std::convert::TryFrom;

/// Channels of the network input: see `fgquality.blend_data.blend_features`.
pub const FEATURE_CHANNELS: u32 = 19;
/// The network input as the shaders store it: padded with a zero channel to a multiple of four for vector loads.
pub const FEATURE_STRIDE: u32 = 20;
/// Candidates the network weighs: previous tap, current tap, generated frame.
pub const CANDIDATES: u32 = 3;
/// Most output channels of a hidden layer that `blend_conv.comp` holds in registers.
pub const MAX_HIDDEN_CHANNELS: u32 = 16;

const MAGIC: &[u8; 4] = b"FGBL";
const VERSION: u32 = 1;
const LAYERS: usize = 3;
const KERNEL_TAPS: usize = 9;
const HEADER_BYTES: usize = 12;
const LAYER_HEADER_BYTES: usize = 8;

/// One 3x3 convolution: `values` holds the kernel as `[output][tap][input]` followed by one bias per output.
#[derive(Clone, Debug, PartialEq)]
pub struct ConvolutionLayer {
    pub inputs: u32,
    pub outputs: u32,
    pub values: Vec<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BlendWeights {
    pub layers: [ConvolutionLayer; LAYERS],
}

fn half_to_float(bits: u16) -> f32 {
    let sign = u32::from(bits >> 15) << 31;
    let exponent = u32::from((bits >> 10) & 0x1f);
    let fraction = bits & 0x3ff;
    match exponent {
        0 => {
            let magnitude = f32::from(fraction) * 2.0_f32.powi(-24);
            if sign == 0 {
                magnitude
            } else {
                -magnitude
            }
        }
        0x1f => f32::from_bits(sign | 0x7f80_0000 | (u32::from(fraction) << 13)),
        _ => f32::from_bits(sign | ((exponent + 112) << 23) | (u32::from(fraction) << 13)),
    }
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, String> {
    let end = offset + 4;
    let word = bytes.get(offset..end).ok_or("weights file ends inside a header")?;
    Ok(u32::from_le_bytes([word[0], word[1], word[2], word[3]]))
}

impl BlendWeights {
    /// # Errors
    /// A wrong magic or version, a size mismatch, trailing bytes, or a network shape the shaders do not support.
    pub fn parse(bytes: &[u8]) -> Result<BlendWeights, String> {
        if bytes.get(..4) != Some(MAGIC.as_slice()) || read_u32(bytes, 4)? != VERSION {
            return Err("not a version 1 blend weights file".to_string());
        }
        let count = usize::try_from(read_u32(bytes, 8)?).map_err(|error| error.to_string())?;
        if count != LAYERS {
            return Err(format!("{count} layers in the weights file, {LAYERS} supported"));
        }
        let mut offset = HEADER_BYTES;
        let mut layers = Vec::with_capacity(LAYERS);
        for _ in 0..LAYERS {
            let outputs = read_u32(bytes, offset)?;
            let inputs = read_u32(bytes, offset + 4)?;
            offset += LAYER_HEADER_BYTES;
            let value_count = usize::try_from(outputs).map_err(|error| error.to_string())?
                * (KERNEL_TAPS * usize::try_from(inputs).map_err(|error| error.to_string())? + 1);
            let end = offset + value_count * 2;
            let raw = bytes.get(offset..end).ok_or("weights file ends inside a layer")?;
            let values = raw
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| half_to_float(u16::from_le_bytes(*pair)))
                .collect();
            layers.push(ConvolutionLayer {
                inputs,
                outputs,
                values,
            });
            offset = end;
        }
        if offset != bytes.len() {
            return Err("weights file has trailing bytes".to_string());
        }
        let mut layers = layers.into_iter();
        let (Some(first), Some(second), Some(third)) = (layers.next(), layers.next(), layers.next()) else {
            return Err("fewer layers than the header announced".to_string());
        };
        let weights = BlendWeights {
            layers: [first, second, third],
        };
        weights.check_shape()?;
        Ok(weights)
    }

    fn check_shape(&self) -> Result<(), String> {
        let [first, second, third] = &self.layers;
        let chained = first.outputs == second.inputs && second.outputs == third.inputs;
        let hidden = first.outputs.max(second.outputs) <= MAX_HIDDEN_CHANNELS
            && first.outputs.is_multiple_of(4)
            && second.outputs.is_multiple_of(4);
        if first.inputs != FEATURE_CHANNELS || third.outputs != CANDIDATES || !chained || !hidden {
            return Err(format!(
                "unsupported network {} -> {} -> {} -> {} (want {FEATURE_CHANNELS} -> up to {MAX_HIDDEN_CHANNELS} -> up to {MAX_HIDDEN_CHANNELS} -> {CANDIDATES})",
                first.inputs, first.outputs, second.outputs, third.outputs
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn half_bytes(value: f32) -> [u8; 2] {
        let bits: u16 = if value == 1.0 { 0x3c00 } else { 0 };
        bits.to_le_bytes()
    }

    fn file(shape: [(u32, u32); 3], magic: &[u8; 4]) -> Vec<u8> {
        let mut bytes = magic.to_vec();
        bytes.extend(1u32.to_le_bytes());
        bytes.extend(3u32.to_le_bytes());
        for (outputs, inputs) in shape {
            bytes.extend(outputs.to_le_bytes());
            bytes.extend(inputs.to_le_bytes());
            for _ in 0..outputs * (9 * inputs + 1) {
                bytes.extend(half_bytes(1.0));
            }
        }
        bytes
    }

    #[test]
    fn halves_decode_to_their_values() {
        assert_eq!(half_to_float(0x3c00), 1.0);
        assert_eq!(half_to_float(0xc000), -2.0);
        assert_eq!(half_to_float(0x7bff), 65504.0);
        assert_eq!(half_to_float(0x0001), 2.0_f32.powi(-24));
        assert!(half_to_float(0x7e00).is_nan());
    }

    #[test]
    fn a_file_of_the_supported_shape_parses() {
        let weights = BlendWeights::parse(&file([(16, 19), (16, 16), (3, 16)], MAGIC)).expect("valid file");
        assert_eq!(weights.layers[0].values.len(), 16 * (9 * 19 + 1));
        assert!(weights.layers[2].values.iter().all(|&value| value == 1.0));
    }

    #[test]
    fn a_wrong_magic_a_wrong_shape_and_trailing_bytes_are_refused() {
        assert!(BlendWeights::parse(&file([(16, 19), (16, 16), (3, 16)], b"NOPE")).is_err());
        assert!(BlendWeights::parse(&file([(16, 18), (16, 16), (3, 16)], MAGIC)).is_err());
        assert!(BlendWeights::parse(&file([(24, 19), (24, 24), (3, 24)], MAGIC)).is_err());
        let mut bytes = file([(16, 19), (16, 16), (3, 16)], MAGIC);
        bytes.push(0);
        assert!(BlendWeights::parse(&bytes).is_err());
        bytes.truncate(40);
        assert!(BlendWeights::parse(&bytes).is_err());
    }
}
