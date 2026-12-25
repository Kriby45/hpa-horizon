fn catharsis_slot(slot: usize, stack: &Option<ItemStack>) {
    // Menu slot `300 + n` is slot `n` of the open container; the player's own come before.
    let shown = stack.is_some() && (300..600).contains(&slot);
    ::catharsis::draw_slot(shown.then(|| slot - 300));
}
