fn catharsis_packs(mut enabled: ::std::vec::Vec<Pack>) -> ::std::vec::Vec<Pack> {
    crate::game::packs::catharsis_packs::turn_on(&mut enabled);
    enabled
}