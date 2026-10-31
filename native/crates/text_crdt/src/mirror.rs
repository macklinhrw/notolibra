//! Following a replica's patches outside it (`src/text/mirror.ts`): a plain
//! copy of its text, and offsets carried through its changes.

use crate::buffer::{Bias, Patch};

/// Applies sequential patches to a copy of the text.
pub fn apply_patches(text: &mut String, patches: &[Patch]) {
    for patch in patches {
        text.replace_range(patch.start..patch.end, &patch.text);
    }
}

/// Where an offset from before some patches ends up after them.
pub fn map_offset(mut offset: usize, patches: &[Patch], bias: Bias) -> usize {
    for patch in patches {
        // Before the patch: unmoved.
        if offset < patch.start || (offset == patch.start && bias == Bias::Left) {
            continue;
        }
        if offset >= patch.end && offset > patch.start {
            // After it: shifted by the change in length.
            offset = offset + patch.text.len() - (patch.end - patch.start);
        } else {
            // Inside it, or right at an insertion: to whichever edge the bias prefers.
            offset = patch.start + if bias == Bias::Left { 0 } else { patch.text.len() };
        }
    }
    offset
}
