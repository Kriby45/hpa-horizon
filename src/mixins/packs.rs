fn hpa_packs(mut enabled: ::std::vec::Vec<Pack>) -> ::std::vec::Vec<Pack> {
    crate::game::packs::hpa_packs::turn_on(&mut enabled);
    enabled
}