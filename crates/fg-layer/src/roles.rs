//! Finds the velocity, depth and HUD-less colour images from one frame's render passes.

use ash::vk;
use std::collections::HashMap;

pub struct Attachment {
    pub image: u64,
    pub format: vk::Format,
    pub width: u32,
    pub height: u32,
    pub swapchain: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Roles {
    pub velocity: u64,
    pub depth: u64,
    pub hudless: u64,
}

const MIN_PASSES_FOR_PERSISTENT_TARGET: usize = 3;

fn is_depth_format(format: vk::Format) -> bool {
    matches!(
        format,
        vk::Format::D32_SFLOAT | vk::Format::D32_SFLOAT_S8_UINT | vk::Format::D24_UNORM_S8_UINT
    )
}

fn most_used(passes: &[Vec<Attachment>], width: u32, height: u32, accept: impl Fn(vk::Format) -> bool) -> Option<u64> {
    let mut counts: HashMap<u64, usize> = HashMap::new();
    for attachment in passes.iter().flatten() {
        if attachment.width == width
            && attachment.height == height
            && !attachment.swapchain
            && accept(attachment.format)
        {
            *counts.entry(attachment.image).or_default() += 1;
        }
    }
    counts
        .into_iter()
        .filter(|(_, count)| *count >= MIN_PASSES_FOR_PERSISTENT_TARGET)
        .max_by_key(|(image, count)| (*count, *image))
        .map(|(image, _)| image)
}

/// The HUD-less colour is the last full-size `B10G11R11` target written before the first
/// pass that renders into a swapchain image.
pub fn identify(passes: &[Vec<Attachment>], width: u32, height: u32) -> Option<Roles> {
    let velocity = most_used(passes, width, height, |format| format == vk::Format::R16G16_SFLOAT)?;
    let depth = most_used(passes, width, height, is_depth_format)?;
    let first_swapchain_pass = passes
        .iter()
        .position(|pass| pass.iter().any(|attachment| attachment.swapchain))?;
    let hudless = passes[..first_swapchain_pass].iter().rev().find_map(|pass| {
        pass.iter()
            .find(|attachment| {
                attachment.format == vk::Format::B10G11R11_UFLOAT_PACK32
                    && attachment.width == width
                    && attachment.height == height
            })
            .map(|attachment| attachment.image)
    })?;
    Some(Roles {
        velocity,
        depth,
        hudless,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(image: u64, format: vk::Format) -> Attachment {
        Attachment {
            image,
            format,
            width: 1280,
            height: 800,
            swapchain: false,
        }
    }

    fn swapchain_target() -> Attachment {
        Attachment {
            image: 900,
            format: vk::Format::B8G8R8A8_UNORM,
            width: 1280,
            height: 800,
            swapchain: true,
        }
    }

    fn frame() -> Vec<Vec<Attachment>> {
        let mut passes = Vec::new();
        for _ in 0..4 {
            passes.push(vec![
                target(11301, vk::Format::R8G8B8A8_SRGB),
                target(11393, vk::Format::R16G16_SFLOAT),
                target(71, vk::Format::D32_SFLOAT_S8_UINT),
            ]);
        }
        passes.push(vec![target(11523, vk::Format::B10G11R11_UFLOAT_PACK32)]);
        passes.push(vec![target(64, vk::Format::R16G16B16A16_SFLOAT)]);
        passes.push(vec![swapchain_target()]);
        passes.push(vec![swapchain_target(), target(71, vk::Format::D32_SFLOAT_S8_UINT)]);
        passes
    }

    #[test]
    fn finds_all_three_roles() {
        let roles = identify(&frame(), 1280, 800).unwrap();
        assert_eq!(
            roles,
            Roles {
                velocity: 11393,
                depth: 71,
                hudless: 11523
            }
        );
    }

    #[test]
    fn ignores_other_resolutions() {
        assert_eq!(identify(&frame(), 1920, 1080), None);
    }

    #[test]
    fn needs_velocity() {
        let passes: Vec<_> = frame()
            .into_iter()
            .map(|pass| {
                pass.into_iter()
                    .filter(|a| a.format != vk::Format::R16G16_SFLOAT)
                    .collect()
            })
            .collect();
        assert_eq!(identify(&passes, 1280, 800), None);
    }

    #[test]
    fn hud_less_must_precede_swapchain_pass() {
        let mut passes = frame();
        passes.push(vec![target(555, vk::Format::B10G11R11_UFLOAT_PACK32)]);
        assert_eq!(identify(&passes, 1280, 800).unwrap().hudless, 11523);
    }
}
