fn catharsis_worn_mobs(
    value: horizon_client::mobs::render::WornArmor<'_>,
) -> horizon_client::mobs::render::WornArmor<'_> {
    let mut worn = value;
    for (piece, new) in worn.armor.iter_mut().zip(catharsis_armor::take()) {
        let Some(new) = new else { continue };
        let trim = piece.take().and_then(|piece| piece.trim);
        *piece = new.map(|layers| horizon_client::mobs::render::WornPiece { layers, trim });
    }
    worn
}