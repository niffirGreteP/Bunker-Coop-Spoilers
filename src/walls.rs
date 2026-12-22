//! Walls for the top-down maps. The maps' static geometry (static objects and planes that collide)
//! is cut 1.2 m above each floor next to it, the way a floor plan is drawn, so a line is a wall a
//! player would bump into at chest height. For each mesh the collision shapes (`_collider…` and
//! `_charcollider…` in the .dae) are used when it has them, else the mesh itself.

use anyhow::{Context, Result};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

/// A wall line, seen from above (x, z).
#[derive(Clone, Copy, Debug)]
pub struct WallSeg {
    pub a: [f32; 2],
    pub b: [f32; 2],
}

type V3 = [f32; 3];
type Tri = [V3; 3];
type M4 = [[f32; 4]; 4];

/// How far above a floor the walls are cut.
pub const CUT_HEIGHT: f32 = 1.2;

// ----------------------------------------------------------------------------------------------
// Matrices (row-major, column vectors: p' = M p)

const IDENT: M4 = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];

fn mul(a: &M4, b: &M4) -> M4 {
    let mut r = [[0.0; 4]; 4];
    for i in 0..4 {
        for j in 0..4 {
            r[i][j] = (0..4).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    r
}

fn apply(m: &M4, p: V3) -> V3 {
    let mut r = [0.0; 3];
    for i in 0..3 {
        r[i] = m[i][0] * p[0] + m[i][1] * p[1] + m[i][2] * p[2] + m[i][3];
    }
    r
}

/// The determinant of the 3x3 part: negative when the transform mirrors (and so flips the winding).
fn det3(m: &M4) -> f32 {
    m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0]) + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
}

/// A triangle moved by a transform, keeping which side is its front.
fn apply_tri(m: &M4, t: &Tri) -> Tri {
    let (a, b, c) = (apply(m, t[0]), apply(m, t[1]), apply(m, t[2]));
    if det3(m) < 0.0 { [a, c, b] } else { [a, b, c] }
}

fn translate(t: V3) -> M4 {
    let mut m = IDENT;
    m[0][3] = t[0];
    m[1][3] = t[1];
    m[2][3] = t[2];
    m
}

fn scale(s: V3) -> M4 {
    let mut m = IDENT;
    m[0][0] = s[0];
    m[1][1] = s[1];
    m[2][2] = s[2];
    m
}

fn rot_x(a: f32) -> M4 {
    let (s, c) = a.sin_cos();
    [[1.0, 0.0, 0.0, 0.0], [0.0, c, -s, 0.0], [0.0, s, c, 0.0], [0.0, 0.0, 0.0, 1.0]]
}

fn rot_y(a: f32) -> M4 {
    let (s, c) = a.sin_cos();
    [[c, 0.0, s, 0.0], [0.0, 1.0, 0.0, 0.0], [-s, 0.0, c, 0.0], [0.0, 0.0, 0.0, 1.0]]
}

fn rot_z(a: f32) -> M4 {
    let (s, c) = a.sin_cos();
    [[c, -s, 0.0, 0.0], [s, c, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]]
}

/// Rotation about an axis (Collada's <rotate>, angle in degrees).
fn rot_axis(ax: V3, deg: f32) -> M4 {
    let l = (ax[0] * ax[0] + ax[1] * ax[1] + ax[2] * ax[2]).sqrt();
    if l == 0.0 {
        return IDENT;
    }
    let (x, y, z) = (ax[0] / l, ax[1] / l, ax[2] / l);
    let (s, c) = deg.to_radians().sin_cos();
    let t = 1.0 - c;
    [
        [t * x * x + c, t * x * y - s * z, t * x * z + s * y, 0.0],
        [t * x * y + s * z, t * y * y + c, t * y * z - s * x, 0.0],
        [t * x * z - s * y, t * y * z + s * x, t * z * z + c, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

/// A map object's placement: WorldPos, Rotation (Euler, X then Y then Z) and Scale.
fn placement(pos: V3, rot: V3, scl: V3) -> M4 {
    let r = mul(&rot_z(rot[2]), &mul(&rot_y(rot[1]), &rot_x(rot[0])));
    mul(&translate(pos), &mul(&r, &scale(scl)))
}

// ----------------------------------------------------------------------------------------------
// Collada

fn floats(s: &str) -> Vec<f32> {
    s.split_ascii_whitespace().filter_map(|v| v.parse().ok()).collect()
}

fn ints(s: &str) -> Vec<usize> {
    s.split_ascii_whitespace().filter_map(|v| v.parse().ok()).collect()
}

fn child<'a>(n: roxmltree::Node<'a, 'a>, tag: &str) -> Option<roxmltree::Node<'a, 'a>> {
    n.children().find(|c| c.has_tag_name(tag))
}

/// A mesh's triangles in its own space: the collision shapes and the rest.
#[derive(Default)]
struct Model {
    colliders: Vec<Tri>,
    visual: Vec<Tri>,
}

impl Model {
    fn collision(&self) -> &[Tri] {
        if self.colliders.is_empty() { &self.visual } else { &self.colliders }
    }
}

fn is_collider(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.contains("collider") && !n.contains("noncharcollider")
}

/// The triangles of a <geometry>'s mesh.
fn geometry_tris(g: roxmltree::Node) -> Vec<Tri> {
    let mut out = vec![];
    let Some(mesh) = child(g, "mesh") else { return out };
    // sources: id -> (floats, stride)
    let mut sources: HashMap<&str, (Vec<f32>, usize)> = HashMap::new();
    for s in mesh.children().filter(|c| c.has_tag_name("source")) {
        let Some(fa) = child(s, "float_array") else { continue };
        let stride = child(s, "technique_common")
            .and_then(|t| child(t, "accessor"))
            .and_then(|a| a.attribute("stride"))
            .and_then(|v| v.parse().ok())
            .unwrap_or(3);
        sources.insert(s.attribute("id").unwrap_or(""), (floats(fa.text().unwrap_or("")), stride));
    }
    // <vertices id> -> its POSITION source
    let mut vertices: HashMap<&str, &str> = HashMap::new();
    for v in mesh.children().filter(|c| c.has_tag_name("vertices")) {
        if let Some(i) = v.children().find(|i| i.has_tag_name("input") && i.attribute("semantic") == Some("POSITION")) {
            vertices.insert(v.attribute("id").unwrap_or(""), i.attribute("source").unwrap_or("").trim_start_matches('#'));
        }
    }
    for prim in mesh.children().filter(|c| c.has_tag_name("triangles") || c.has_tag_name("polylist") || c.has_tag_name("polygons")) {
        let inputs: Vec<_> = prim.children().filter(|i| i.has_tag_name("input")).collect();
        let stride = inputs.iter().filter_map(|i| i.attribute("offset")?.parse::<usize>().ok()).max().unwrap_or(0) + 1;
        let Some(vin) = inputs.iter().find(|i| i.attribute("semantic") == Some("VERTEX")) else { continue };
        let voff: usize = vin.attribute("offset").and_then(|v| v.parse().ok()).unwrap_or(0);
        let vsrc = vin.attribute("source").unwrap_or("").trim_start_matches('#');
        let Some((pos, pstride)) = vertices.get(vsrc).and_then(|s| sources.get(s)) else { continue };
        let point = |k: usize| -> Option<V3> {
            let b = k * pstride;
            Some([*pos.get(b)?, *pos.get(b + 1)?, *pos.get(b + 2)?])
        };
        // polygons as lists of position indices
        let mut polys: Vec<Vec<usize>> = vec![];
        let idx_of = |p: &[usize], v: usize| p.get(v * stride + voff).copied();
        if prim.has_tag_name("polygons") {
            for p in prim.children().filter(|c| c.has_tag_name("p")) {
                let p = ints(p.text().unwrap_or(""));
                polys.push((0..p.len() / stride).filter_map(|v| idx_of(&p, v)).collect());
            }
        } else {
            let p = child(prim, "p").map(|p| ints(p.text().unwrap_or(""))).unwrap_or_default();
            let counts: Vec<usize> = if prim.has_tag_name("polylist") {
                child(prim, "vcount").map(|c| ints(c.text().unwrap_or(""))).unwrap_or_default()
            } else {
                vec![3; p.len() / stride / 3]
            };
            let mut v = 0;
            for n in counts {
                polys.push((v..v + n).filter_map(|k| idx_of(&p, k)).collect());
                v += n;
            }
        }
        for poly in polys {
            let pts: Vec<V3> = poly.iter().filter_map(|&k| point(k)).collect();
            for i in 1..pts.len().saturating_sub(1) {
                out.push([pts[0], pts[i], pts[i + 1]]);
            }
        }
    }
    out
}

fn node_transform(n: roxmltree::Node) -> M4 {
    let mut m = IDENT;
    for t in n.children().filter(|c| c.is_element()) {
        let v = floats(t.text().unwrap_or(""));
        let tm = match t.tag_name().name() {
            "matrix" if v.len() == 16 => [[v[0], v[1], v[2], v[3]], [v[4], v[5], v[6], v[7]], [v[8], v[9], v[10], v[11]], [v[12], v[13], v[14], v[15]]],
            "translate" if v.len() == 3 => translate([v[0], v[1], v[2]]),
            "rotate" if v.len() == 4 => rot_axis([v[0], v[1], v[2]], v[3]),
            "scale" if v.len() == 3 => scale([v[0], v[1], v[2]]),
            _ => continue,
        };
        m = mul(&m, &tm);
    }
    m
}

fn load_dae(path: &Path) -> Result<Model> {
    let bytes = fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let txt = String::from_utf8_lossy(&bytes);
    let doc = roxmltree::Document::parse(&txt).with_context(|| format!("{}", path.display()))?;
    let root = doc.root_element();
    let asset = child(root, "asset");
    let z_up = asset.and_then(|a| child(a, "up_axis")).and_then(|u| u.text()).is_some_and(|t| t.trim() == "Z_UP");
    let unit: f32 = asset.and_then(|a| child(a, "unit")).and_then(|u| u.attribute("meter")).and_then(|v| v.trim().parse().ok()).unwrap_or(1.0);
    let mut base = scale([unit; 3]);
    if z_up {
        // (x, y, z) -> (x, z, -y)
        base = mul(&[[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, -1.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]], &base);
    }

    let mut geoms: HashMap<&str, (String, Vec<Tri>)> = HashMap::new();
    if let Some(lib) = child(root, "library_geometries") {
        for g in lib.children().filter(|c| c.has_tag_name("geometry")) {
            geoms.insert(g.attribute("id").unwrap_or(""), (g.attribute("name").unwrap_or("").to_string(), geometry_tris(g)));
        }
    }
    let mut model = Model::default();
    let Some(scenes) = child(root, "library_visual_scenes") else { return Ok(model) };
    let Some(scene) = child(scenes, "visual_scene") else { return Ok(model) };
    // walk the node tree
    let mut stack: Vec<(roxmltree::Node, M4, bool)> = scene.children().filter(|c| c.has_tag_name("node")).map(|n| (n, base, false)).collect();
    while let Some((n, parent, parent_collider)) = stack.pop() {
        let m = mul(&parent, &node_transform(n));
        let col = parent_collider || is_collider(n.attribute("name").unwrap_or("")) || is_collider(n.attribute("id").unwrap_or(""));
        for ig in n.children().filter(|c| c.has_tag_name("instance_geometry")) {
            let id = ig.attribute("url").unwrap_or("").trim_start_matches('#');
            if let Some((gname, tris)) = geoms.get(id) {
                let target = if col || is_collider(gname) { &mut model.colliders } else { &mut model.visual };
                target.extend(tris.iter().map(|t| apply_tri(&m, t)));
            }
        }
        for c in n.children().filter(|c| c.has_tag_name("node")) {
            stack.push((c, m, col));
        }
    }
    Ok(model)
}

// ----------------------------------------------------------------------------------------------
// The map's static geometry

/// Mesh files by file name (the engine finds resources by name), and the ones already read.
pub struct Meshes {
    by_name: HashMap<String, PathBuf>,
    loaded: HashMap<String, Option<Model>>,
}

impl Meshes {
    /// A copy of the file index with nothing read yet, for another thread.
    pub fn fresh(&self) -> Meshes {
        Meshes { by_name: self.by_name.clone(), loaded: HashMap::new() }
    }

    pub fn new(root: &Path) -> Meshes {
        let mut by_name = HashMap::new();
        let mut stack = vec![root.join("mods").join("BunkerCoop"), root.join("static_objects"), root.join("entities")];
        // the mod's own files first, so they win
        let mut order = vec![];
        while let Some(dir) = stack.pop() {
            let Ok(rd) = fs::read_dir(&dir) else { continue };
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else if let Some(n) = p.file_name().and_then(|n| n.to_str()) {
                    if n.to_ascii_lowercase().ends_with(".dae") {
                        order.push((n.to_ascii_lowercase(), p));
                    }
                }
            }
        }
        for (n, p) in order {
            by_name.entry(n).or_insert(p);
        }
        Meshes { by_name, loaded: HashMap::new() }
    }

    fn get(&mut self, path: &str) -> Option<&Model> {
        let key = path.rsplit(['/', '\\']).next().unwrap_or(path).to_ascii_lowercase();
        if !self.loaded.contains_key(&key) {
            let m = self.by_name.get(&key).and_then(|p| load_dae(p).ok());
            self.loaded.insert(key.clone(), m);
        }
        self.loaded.get(&key).and_then(|m| m.as_ref())
    }
}

fn attr<'a>(n: &roxmltree::Node<'a, 'a>, k: &str) -> &'a str {
    n.attribute(k).unwrap_or("")
}

fn vec3(s: &str) -> V3 {
    let mut v = [0.0; 3];
    for (i, p) in s.split_whitespace().take(3).enumerate() {
        v[i] = p.parse().unwrap_or(0.0);
    }
    v
}

/// The triangles the player collides with, in world space.
fn collision_tris(dir: &Path, map: &str, meshes: &mut Meshes) -> Result<Vec<Tri>> {
    let mut out = vec![];
    // static objects
    let txt = fs::read_to_string(dir.join(format!("{map}.hpm_StaticObject"))).with_context(|| format!("{map}.hpm_StaticObject"))?;
    let doc = roxmltree::Document::parse(&txt).with_context(|| format!("{map}.hpm_StaticObject"))?;
    for sec in doc.descendants().filter(|n| n.has_tag_name("Section")) {
        let mut files: HashMap<&str, &str> = HashMap::new();
        if let Some(fi) = sec.children().find(|c| c.has_tag_name("FileIndex_StaticObjects")) {
            for f in fi.children().filter(|c| c.has_tag_name("File")) {
                files.insert(attr(&f, "Id"), attr(&f, "Path"));
            }
        }
        for o in sec.descendants().filter(|n| n.has_tag_name("StaticObject")) {
            if attr(&o, "Collides") == "false" {
                continue;
            }
            let Some(path) = files.get(attr(&o, "FileIndex")) else { continue };
            let Some(model) = meshes.get(path) else { continue };
            let m = placement(vec3(attr(&o, "WorldPos")), vec3(attr(&o, "Rotation")), vec3(attr(&o, "Scale")));
            out.extend(model.collision().iter().map(|t| apply_tri(&m, t)));
        }
    }
    // planes
    if let Ok(txt) = fs::read_to_string(dir.join(format!("{map}.hpm_Primitive"))) {
        if let Ok(doc) = roxmltree::Document::parse(&txt) {
            for p in doc.descendants().filter(|n| n.has_tag_name("Plane")) {
                if attr(&p, "Collides") == "false" {
                    continue;
                }
                let (s, e) = (vec3(attr(&p, "StartCorner")), vec3(attr(&p, "EndCorner")));
                // a rectangle in the plane where one coordinate stays the same
                let corners: [V3; 4] = if (e[1] - s[1]).abs() < 1e-4 {
                    [[s[0], s[1], s[2]], [e[0], s[1], s[2]], [e[0], s[1], e[2]], [s[0], s[1], e[2]]]
                } else if (e[2] - s[2]).abs() < 1e-4 {
                    [[s[0], s[1], s[2]], [e[0], s[1], s[2]], [e[0], e[1], s[2]], [s[0], e[1], s[2]]]
                } else {
                    [[s[0], s[1], s[2]], [s[0], e[1], s[2]], [s[0], e[1], e[2]], [s[0], s[1], e[2]]]
                };
                let m = placement(vec3(attr(&p, "WorldPos")), vec3(attr(&p, "Rotation")), vec3(attr(&p, "Scale")));
                let c: Vec<V3> = corners.iter().map(|&c| apply(&m, c)).collect();
                out.push([c[0], c[2], c[1]]);
                out.push([c[0], c[3], c[2]]);
            }
        }
    }
    Ok(out)
}

fn normal_y(t: &Tri) -> f32 {
    let u = [t[1][0] - t[0][0], t[1][1] - t[0][1], t[1][2] - t[0][2]];
    let v = [t[2][0] - t[0][0], t[2][1] - t[0][1], t[2][2] - t[0][2]];
    let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
    let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if l < 1e-9 { 0.0 } else { (n[1] / l).abs() }
}

/// Whether segments ab and pq cross (seen from above).
fn segments_cross(a: [f32; 2], b: [f32; 2], p: [f32; 2], q: [f32; 2]) -> bool {
    let side = |o: [f32; 2], u: [f32; 2], v: [f32; 2]| (u[0] - o[0]) * (v[1] - o[1]) - (u[1] - o[1]) * (v[0] - o[0]);
    let (d1, d2) = (side(p, q, a), side(p, q, b));
    let (d3, d4) = (side(a, b, p), side(a, b, q));
    d1 * d2 < 0.0 && d3 * d4 < 0.0
}

/// Where a triangle crosses the height y, seen from above.
fn cut(t: &Tri, y: f32) -> Option<([f32; 2], [f32; 2])> {
    let mut pts: Vec<[f32; 2]> = vec![];
    for i in 0..3 {
        let (p, q) = (t[i], t[(i + 1) % 3]);
        if (p[1] - y) * (q[1] - y) < 0.0 {
            let f = (y - p[1]) / (q[1] - p[1]);
            pts.push([p[0] + f * (q[0] - p[0]), p[2] + f * (q[2] - p[2])]);
        }
    }
    (pts.len() == 2).then(|| (pts[0], pts[1]))
}

type Bbox = (f32, f32, f32, f32, f32, f32); // x0, x1, z0, z1, y0, y1

fn bbox(t: &Tri) -> Bbox {
    let mn = |i: usize| t[0][i].min(t[1][i]).min(t[2][i]);
    let mx = |i: usize| t[0][i].max(t[1][i]).max(t[2][i]);
    (mn(0), mx(0), mn(2), mx(2), mn(1), mx(1))
}

/// The walkable surfaces seen from above: in each 0.5 m cell, the heights of the surfaces a
/// player can stand on (slopes up to about 45°), and which of them can be walked to.
struct Floors {
    x0: f32,
    z0: f32,
    w: i32,
    h: i32,
    heights: Vec<Vec<f32>>,
    /// The steep triangles (walls), by 2 m cell: a step at body height through one is blocked.
    walls: Vec<Tri>,
    wall_cells: HashMap<(i32, i32), Vec<usize>>,
    /// The room above each surface, up to the next one in the cell.
    room: Vec<Vec<f32>>,
    reached: Vec<Vec<bool>>,
}

impl Floors {
    const CELL: f32 = 0.5;
    /// The highest step a player walks up.
    const STEP: f32 = 0.45;
    /// The room a player needs above a surface: enough to crawl (the maps have crawlspaces);
    /// shelves are closer together than that.
    const HEADROOM: f32 = 0.9;

    fn new(tris: &[Tri]) -> Floors {
        let walkable: Vec<&Tri> = tris.iter().filter(|t| normal_y(t) > 0.7).collect();
        let (mut x0, mut x1, mut z0, mut z1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
        for t in &walkable {
            let b = bbox(t);
            x0 = x0.min(b.0);
            x1 = x1.max(b.1);
            z0 = z0.min(b.2);
            z1 = z1.max(b.3);
        }
        if x0 > x1 {
            return Floors { x0: 0.0, z0: 0.0, w: 0, h: 0, heights: vec![], walls: vec![], wall_cells: HashMap::new(), room: vec![], reached: vec![] };
        }
        let w = ((x1 - x0) / Self::CELL) as i32 + 1;
        let h = ((z1 - z0) / Self::CELL) as i32 + 1;
        let mut f = Floors { x0, z0, w, h, heights: vec![vec![]; (w * h) as usize], walls: vec![], wall_cells: HashMap::new(), room: vec![], reached: vec![] };
        for t in walkable {
            let b = bbox(t);
            let (cx0, cz0) = f.cell(b.0, b.2);
            let (cx1, cz1) = f.cell(b.1, b.3);
            // the plane's height at (x, z)
            let (p, q, r) = (t[0], t[1], t[2]);
            let det = (q[0] - p[0]) * (r[2] - p[2]) - (r[0] - p[0]) * (q[2] - p[2]);
            if det.abs() < 1e-9 {
                continue;
            }
            for cz in cz0..=cz1 {
                for cx in cx0..=cx1 {
                    let x = f.x0 + (cx as f32 + 0.5) * Self::CELL;
                    let z = f.z0 + (cz as f32 + 0.5) * Self::CELL;
                    let u = ((x - p[0]) * (r[2] - p[2]) - (r[0] - p[0]) * (z - p[2])) / det;
                    let v = ((q[0] - p[0]) * (z - p[2]) - (x - p[0]) * (q[2] - p[2])) / det;
                    // the cell's centre in the triangle, or the triangle smaller than the cell
                    let inside = u >= -0.01 && v >= -0.01 && u + v <= 1.01;
                    let tiny = cx0 == cx1 && cz0 == cz1;
                    if inside || tiny {
                        let y = if inside { p[1] + u * (q[1] - p[1]) + v * (r[1] - p[1]) } else { (p[1] + q[1] + r[1]) / 3.0 };
                        let hs = &mut f.heights[(cz * w + cx) as usize];
                        if !hs.iter().any(|&o| (o - y).abs() < 0.1) {
                            hs.push(y);
                        }
                    }
                }
            }
        }
        // (surfaces closer than 0.15 m are the same floor, e.g. a rug on it)
        f.room = f.heights.iter().map(|hs| hs.iter().map(|&y| hs.iter().filter(|&&o| o > y + 0.15).map(|&o| o - y).fold(f32::INFINITY, f32::min)).collect()).collect();
        f.reached = f.heights.iter().map(|hs| vec![false; hs.len()]).collect();
        f.walls = tris.iter().filter(|t| normal_y(t) < 0.5).copied().collect();
        for (i, t) in f.walls.iter().enumerate() {
            let b = bbox(t);
            for cx in Self::wall_cell(b.0)..=Self::wall_cell(b.1) {
                for cz in Self::wall_cell(b.2)..=Self::wall_cell(b.3) {
                    f.wall_cells.entry((cx, cz)).or_default().push(i);
                }
            }
        }
        f
    }

    fn wall_cell(v: f32) -> i32 {
        (v / 2.0).floor() as i32
    }

    /// Whether a wall stands between two points (seen from above) at height y.
    fn blocked(&self, a: [f32; 2], b: [f32; 2], y: f32) -> bool {
        let (x0, x1) = (a[0].min(b[0]), a[0].max(b[0]));
        let (z0, z1) = (a[1].min(b[1]), a[1].max(b[1]));
        for cx in Self::wall_cell(x0)..=Self::wall_cell(x1) {
            for cz in Self::wall_cell(z0)..=Self::wall_cell(z1) {
                let Some(ids) = self.wall_cells.get(&(cx, cz)) else { continue };
                for &i in ids {
                    if let Some((p, q)) = cut(&self.walls[i], y) {
                        if segments_cross(a, b, p, q) {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    fn centre(&self, cx: i32, cz: i32) -> [f32; 2] {
        [self.x0 + (cx as f32 + 0.5) * Self::CELL, self.z0 + (cz as f32 + 0.5) * Self::CELL]
    }

    fn cell(&self, x: f32, z: f32) -> (i32, i32) {
        (
            (((x - self.x0) / Self::CELL) as i32).clamp(0, (self.w - 1).max(0)),
            (((z - self.z0) / Self::CELL) as i32).clamp(0, (self.h - 1).max(0)),
        )
    }

    /// Walk from the surface under each seed (x, y, z: a point standing on or just above a floor).
    /// How far the floor may rise or fall away from the floors next to the seeds (path nodes and the
    /// like): enough for a flight of stairs between two nodes, not for climbing onto a roof.
    const DRIFT: f32 = 1.5;
    /// How close (in cells) a floor must be to a seed to count as next to it.
    const NEAR: i32 = 3;

    fn spread(&mut self, seeds: &[V3]) {
        // (cell, floor index, the height the last floor next to a seed had)
        let mut queue: std::collections::VecDeque<(i32, i32, usize, f32)> = Default::default();
        let mut anchors: HashMap<(i32, i32), Vec<f32>> = HashMap::new();
        for s in seeds {
            if self.w == 0 || s[0] < self.x0 || s[2] < self.z0 {
                continue;
            }
            let (cx, cz) = self.cell(s[0], s[2]);
            let hs = &self.heights[(cz * self.w + cx) as usize];
            // the highest surface at most a little above the seed and not far below it
            let room = &self.room[(cz * self.w + cx) as usize];
            let best = hs.iter().enumerate().filter(|(i, y)| room[*i] >= Self::HEADROOM && **y <= s[1] + 0.3 && **y >= s[1] - 2.5).max_by(|a, b| a.1.total_cmp(b.1));
            if let Some((i, &y)) = best {
                queue.push_back((cx, cz, i, y));
                for dz in -Self::NEAR..=Self::NEAR {
                    for dx in -Self::NEAR..=Self::NEAR {
                        anchors.entry((cx + dx, cz + dz)).or_default().push(y);
                    }
                }
            }
        }
        while let Some((cx, cz, i, anchor)) = queue.pop_front() {
            let k = (cz * self.w + cx) as usize;
            if self.reached[k][i] {
                continue;
            }
            self.reached[k][i] = true;
            let y = self.heights[k][i];
            let room = self.room[k][i];
            let anchor = match anchors.get(&(cx, cz)) {
                Some(a) if a.iter().any(|&h| (h - y).abs() < 0.6) => y,
                _ => anchor,
            };
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (nx, nz) = (cx + dx, cz + dz);
                if nx < 0 || nz < 0 || nx >= self.w || nz >= self.h {
                    continue;
                }
                let nk = (nz * self.w + nx) as usize;
                for (j, &ny) in self.heights[nk].iter().enumerate() {
                    if !self.reached[nk][j] && self.room[nk][j] >= Self::HEADROOM && (ny - y).abs() <= Self::STEP && (ny - anchor).abs() <= Self::DRIFT {
                        // body height: the higher floor, plus a little under half the lower room
                        let body = y.max(ny) + 0.9f32.min(room.min(self.room[nk][j]) * 0.45);
                        if !self.blocked(self.centre(cx, cz), self.centre(nx, nz), body) {
                            queue.push_back((nx, nz, j, anchor));
                        }
                    }
                }
            }
        }
    }

    /// The reachable floors (height, room above) in the cells within `m` of a box seen from above.
    fn reached_near(&self, x0: f32, x1: f32, z0: f32, z1: f32, m: f32, mut f: impl FnMut(f32, f32)) {
        if self.w == 0 {
            return;
        }
        let (cx0, cz0) = self.cell(x0 - m, z0 - m);
        let (cx1, cz1) = self.cell(x1 + m, z1 + m);
        for cz in cz0..=cz1 {
            for cx in cx0..=cx1 {
                let k = (cz * self.w + cx) as usize;
                for (i, &y) in self.heights[k].iter().enumerate() {
                    if self.reached[k][i] {
                        f(y, self.room[k][i]);
                    }
                }
            }
        }
    }
}

/// The map's walls: every steep collision triangle cut CUT_HEIGHT above each floor next to it
/// that a player can walk to. `seeds` are points known to be walkable (on or just above a floor).
pub fn map_walls(root: &Path, map: &str, meshes: &mut Meshes, seeds: &[V3]) -> Result<Vec<WallSeg>> {
    let tris = collision_tris(&root.join("maps").join(map), map, meshes)?;
    let mut floors = Floors::new(&tris);
    floors.spread(seeds);
    let mut out = vec![];
    // (floor, height of the cut); floors closer than 0.6 m get one cut
    let mut levels: Vec<(f32, f32)> = vec![];
    for w in tris.iter().filter(|t| normal_y(t) < 0.5) {
        let (x0, x1, z0, z1, y0, y1) = bbox(w);
        if y1 - y0 < 0.05 {
            continue;
        }
        levels.clear();
        floors.reached_near(x0, x1, z0, z1, 1.0, |f, room| {
            // in a low space (a crawlspace) halfway up
            let c = f + CUT_HEIGHT.min(room / 2.0);
            if c > y0 && c < y1 && !levels.iter().any(|l| (l.0 - f).abs() < 0.6) {
                levels.push((f, c));
            }
        });
        for &(_, c) in &levels {
            if let Some((a, b)) = cut(w, c) {
                out.push(WallSeg { a, b });
            }
        }
    }
    Ok(tidy(out))
}

/// Drops the slivers and the lines drawn twice (meshes overlapping, a wall cut for two floors close
/// together).
fn tidy(segs: Vec<WallSeg>) -> Vec<WallSeg> {
    let q = |p: [f32; 2]| ((p[0] * 50.0).round() as i32, (p[1] * 50.0).round() as i32);
    let mut seen = std::collections::HashSet::new();
    segs.into_iter()
        .filter(|s| {
            let (a, b) = (q(s.a), q(s.b));
            a != b && seen.insert(if a < b { (a, b) } else { (b, a) })
        })
        .collect()
}
