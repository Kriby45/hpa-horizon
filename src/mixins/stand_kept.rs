fn catharsis_stand_kept(mut value: StandEpoch) -> StandEpoch {
    // A stand's draw is kept until this changes: the packs' armour may choose by the class or the hour.
    value.assets ^= ::catharsis::look().rotate_left(32);
    value
}
