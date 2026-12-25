fn catharsis_worn_mobs_start(game: &Game<'_>, m: &Mob) {
    catharsis_armor::prepare(&game.armor_stand_assets, game.res.items(), m);
}
