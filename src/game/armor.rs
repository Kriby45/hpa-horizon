//! The packs' armour on mobs and players.
use super::{ArmorStandAssets, Mob};
use horizon_client::items::Items;
use horizon_client::mobs::render::EquipmentLayers;
use horizon_items::equipment::{ARMOR, LEGS, SLOT_NAMES};
use std::cell::Cell;
use std::collections::HashSet;
use std::sync::{Mutex, PoisonError};

/// Per armour slot, what the packs draw there: `None` when they leave the piece as it is.
pub type Pieces = [Option<Option<&'static EquipmentLayers>>; 4];

/// The layers with this content, kept for good: one copy of each, however often packs reload.
fn kept(layers: &EquipmentLayers) -> &'static EquipmentLayers {
    static KEPT: Mutex<Option<HashSet<&'static EquipmentLayers>>> = Mutex::new(None);
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    let kept = kept.get_or_insert_default();
    if let Some(found) = kept.get(layers) {
        return found;
    }
    let layers: &'static EquipmentLayers = Box::leak(layers.to_vec().into_boxed_slice());
    kept.insert(layers);
    layers
}

thread_local! {
    static PIECES: Cell<Pieces> = const { Cell::new([None; 4]) };
    static HEAD_DRESSED: Cell<bool> = const { Cell::new(false) };
}

/// Finds the pieces of the mob whose armour is being looked up; [`take`] gives them.
pub fn prepare(assets: &ArmorStandAssets, items: &Items, m: &Mob) {
    PIECES.set(pieces(assets, items, m));
}

pub fn take() -> Pieces {
    PIECES.take()
}

fn pieces(assets: &ArmorStandAssets, items: &Items, m: &Mob) -> Pieces {
    if !::catharsis::has_armor() {
        return Pieces::default();
    }
    ARMOR.map(|slot| {
        let stack = m.extra.slot_stack(slot)?;
        let asset = crate::game::resource_tables::catharsis_stack::armor(stack)?;
        let own = horizon_client::item_sync::equippable(stack, items)?;
        if own.slot != SLOT_NAMES[slot] {
            return None;
        }
        let kind = if m.is_baby() {
            "humanoid_baby"
        } else if slot == LEGS {
            "humanoid_leggings"
        } else {
            "humanoid"
        };
        Some(assets.equipment.get(&asset).and_then(|kinds| kinds.get(kind)).map(|l| kept(l)))
    })
}

/// Notes whether the packs dress the head of the armour stand being drawn: it is drawn as
/// armour then, not as a skull.
pub fn look_at_head(head: Option<&horizon_client::items::ItemStack>) {
    let dressed = head.and_then(crate::game::resource_tables::catharsis_stack::armor).is_some();
    HEAD_DRESSED.set(dressed);
}

pub fn head_dressed() -> bool {
    HEAD_DRESSED.get()
}
