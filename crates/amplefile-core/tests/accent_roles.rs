#[test]
fn released_palette_roles_match_for_sixty_light_dark_and_custom_accent_pairs() {
    let rows: Vec<Vec<String>> =
        serde_json::from_str(include_str!("fixtures/appearance/released-colors.json")).unwrap();
    assert_eq!(rows.len(), 60);
    for row in rows {
        let color = |i: usize| u32::from_str_radix(&row[i][1..], 16).unwrap();
        let roles = amplefile_core::resolve_accent_roles(color(2), color(3), row[1] == "light");
        assert_eq!(
            [
                roles.text,
                roles.soft,
                roles.solid,
                roles.on_solid,
                roles.focus,
                roles.on_chosen
            ],
            [color(4), color(5), color(6), color(7), color(8), color(9)],
            "{} {} {}",
            row[0],
            row[1],
            row[2]
        );
    }
}
