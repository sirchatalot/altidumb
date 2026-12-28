//! Boards in space: whether the triangles cover what they should, and parts are where they belong.

mod common;

use engine::{Document, Flat};

fn area_of_ring(ring: &[f32]) -> f64 {
    let points: Vec<[f64; 2]> = ring.chunks(2).map(|p| [p[0].into(), p[1].into()]).collect();
    let next = points.iter().cycle().skip(1);
    let twice: f64 = points
        .iter()
        .zip(next)
        .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
        .sum();
    twice.abs() / 2.0
}

fn area_of_triangles(flat: &Flat) -> f64 {
    flat.triangles.chunks(6).map(area_of_ring).sum()
}

#[test]
fn triangles_cover_boards_and_bodies() {
    let (mut boards, mut bodies, mut below) = (0, 0, 0);
    for path in common::libraries("PcbDoc") {
        let name = path.display();
        let document = Document::open(&path).unwrap();
        let page = &document.pages[0];
        let solid = page.solid();
        let Some((outline, holes)) = solid.board.rings.split_first() else {
            continue;
        };
        let wanted = area_of_ring(outline) - holes.iter().map(|h| area_of_ring(h)).sum::<f64>();
        let area = area_of_triangles(&solid.board);
        assert!(
            (area - wanted).abs() < 0.001 * wanted,
            "{name}: {area} instead of {wanted}"
        );
        boards += 1;
        for body in &solid.bodies {
            assert!(body.high > body.low, "{name}: {body:?}");
            // Outlines that cross themselves cover less than their formula says.
            let [ring] = &body.shape.rings[..] else {
                panic!("{name}: {body:?}")
            };
            let (area, wanted) = (area_of_triangles(&body.shape), area_of_ring(ring));
            assert!(area > 0.5 * wanted, "{name}: {area} of {wanted}");
            let owner = &page.objects[body.object as usize];
            assert!(
                matches!(owner.kind, "Component" | "3D Body"),
                "{name}: {}",
                owner.kind
            );
            below += usize::from(body.is_bottom);
            bodies += 1;
        }
    }
    println!("{boards} boards, {bodies} bodies, {below} of them below");
    assert!(boards > 20 && bodies > 1000 && below > 100);
}
