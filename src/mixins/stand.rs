fn hpa_stand(kind: Option<&'static str>) -> Option<&'static str> {
    // A head the packs dress is worn as armour, not drawn as a skull.
    if hpa_armor::head_dressed() { None } else { kind }
}
