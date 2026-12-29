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

/// The area of a board, by how many points of a grid are on it.
fn area_by_points(outline: &[f32], holes: &[Vec<f32>]) -> f64 {
    const STEPS: usize = 1500;
    let is_in = |ring: &[f32], x: f32, y: f32| {
        let points: Vec<_> = ring.chunks(2).collect();
        let sides = points.iter().zip(points.iter().cycle().skip(1));
        let crossed = sides.filter(|(a, b)| {
            (a[1] > y) != (b[1] > y) && x < (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]) + a[0]
        });
        crossed.count() % 2 == 1
    };
    let bounds = |axis: usize| {
        let values = outline.iter().skip(axis).step_by(2).copied();
        values.fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(v), b.max(v)))
    };
    let ((left, right), (bottom, top)) = (bounds(0), bounds(1));
    let place = |from: f32, to: f32, i: usize| from + (to - from) * (i as f32 + 0.5) / STEPS as f32;
    let mut count = 0;
    for x in (0..STEPS).map(|i| place(left, right, i)) {
        for y in (0..STEPS).map(|i| place(bottom, top, i)) {
            count += usize::from(is_in(outline, x, y) && !holes.iter().any(|h| is_in(h, x, y)));
        }
    }
    let whole = f64::from(right - left) * f64::from(top - bottom);
    whole * count as f64 / (STEPS * STEPS) as f64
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
        // Cutouts that overlap leave more of a board than their areas say.
        let wanted = match (area - wanted).abs() < 0.001 * wanted {
            true => wanted,
            false => area_by_points(outline, holes),
        };
        assert!(
            (area - wanted).abs() < 0.002 * wanted,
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
