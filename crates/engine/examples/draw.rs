//! `draw FILE OUT.png [PAGE] [LEFT,BOTTOM,RIGHT,TOP] [WIDTH]`: draws a page of a file, and says
//! what is on it.

use std::path::Path;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [file, out, rest @ ..] = &args[..] else {
        return Err("usage: draw FILE OUT.png [PAGE] [LEFT,BOTTOM,RIGHT,TOP] [WIDTH]".into());
    };
    let start = std::time::Instant::now();
    let document = engine::Document::open(Path::new(file))?;
    println!(
        "opened in {:?}, {} pages, {} warnings",
        start.elapsed(),
        document.pages.len(),
        document.warnings.len()
    );
    let index = rest.first().map_or(Ok(0), |p| p.parse())?;
    let page = document.pages.get(index).ok_or("no such page")?;
    let shapes: usize = page.scene.layers.iter().map(|l| l.shapes.len()).sum();
    println!(
        "{}: {} objects, {} nets, {shapes} shapes",
        page.name,
        page.objects.len(),
        page.nets.len()
    );
    let mut area = page.area;
    if let Some(given) = rest.get(1).filter(|a| a.contains(',')) {
        let values = given
            .split(',')
            .map(str::parse)
            .collect::<Result<Vec<f32>, _>>()?;
        area = values
            .try_into()
            .map_err(|_| "an area needs four numbers")?;
    }
    let width = rest.get(2).map_or(Ok(1500), |w| w.parse())?;
    let background = if page.layers.is_empty() {
        [112; 3]
    } else {
        [51; 3]
    };
    let shown = |i: &usize| page.layers.get(*i).is_none_or(|l| l.shown);
    let layers = (0..page.scene.layers.len() + 1).filter(shown);
    let image = scene::render_png(&page.scene, area, width, background, layers);
    std::fs::write(out, image.ok_or("nothing to draw")?)?;
    Ok(())
}
