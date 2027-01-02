//! MCP-Server über Standardein- und -ausgabe, damit KI-Programme PixelFlop bedienen können.
//!
//! Versteht die zustandslose Fassung vom 28. Juli 2026 und die älteren Fassungen mit `initialize`.
//! Offene Bilder stehen für ihre Nummer, die jedes Werkzeug als Angabe bekommt.

use crate::actions::{Step, Stroke};
use crate::app::App;
use crate::bridge::{Poster, Stop};
use crate::cli::commands;
use crate::commands::Cmd;
use crate::dialogs::Op;
use crate::remote::{Remote, Res, SaveOpts, adjustment_id, headless};
use crate::tools::Tool;
use pixelflop_core::adjust::Adjustment;
use pixelflop_core::blend::BlendMode;
use pixelflop_core::color::{Mode, default_for};
use pixelflop_core::document::{Document, FillSpec, Layer, LayerId, LayerKind, StrokePos, size_ok};
use pixelflop_core::filters::{self, FILTERS};
use pixelflop_core::io::flat;
use pixelflop_core::paint::Brush;
use pixelflop_core::selection::Combine;
use pixelflop_core::shape::{ShapeKind, ShapeSpec};
use pixelflop_core::text::{Align, TextSpec};
use pixelflop_core::transform::Resample;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use std::io::{BufRead, Write};
use std::path::PathBuf;

pub const MODERN: &str = "2026-07-28";
pub const LEGACY: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
pub const VERSION: &str = "io.modelcontextprotocol/protocolVersion";
pub const INTRO: &str = "PixelFlop is a layered image editor with a second area for parametric 3D models. \
For images: open or create an image first; every other tool takes its `document` number. \
Coordinates are pixels from the top left corner. Colors are \"#rrggbb\" or \"#rrggbbaa\". Look at the result with view_image after changes. \
Use list_options to see available commands, filters, adjustments, blend modes and fonts. \
For 3D objects: create a model with new_model; the 3D tools take its `model` number. Units are millimeters and degrees, z points up, the print bed is z = 0. \
Define the main sizes with set_parameter, draw a sketch with add_sketch, then extrude it with add_feature and refine it; list_options shows the form of all features and shapes. \
Check sizes with describe_model, look with view_model and use check_model before exporting STL with save_model. \
Moving assemblies are made with set_component and add_joint, sweep_joint finds collisions, bolt_holes adds screws, technical drawings with add_drawing and edit_drawing. \
Files are only written by save_image, save_model, save_animation, and by render_model, flat_pattern, nest_parts, mill_part, slice_model and laser_cut with a path.";

/// Liest Anfragen Zeile für Zeile, bis die Eingabe endet.
pub fn serve() {
    let mut s = Server::default();
    let out = std::io::stdout();
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { return };
        if line.trim().is_empty() {
            continue;
        }
        if let Some(r) = s.answer(&line) {
            let mut o = out.lock();
            if writeln!(o, "{r}").and_then(|()| o.flush()).is_err() {
                return;
            }
        }
    }
}

/// Bedient ein eigenes Programm ohne Fenster oder, mit `live`, das offene Fenster.
#[derive(Default)]
pub struct Server {
    own: Option<Box<App>>,
    live: Option<Poster>,
    /// Vor Zugriffen auf Dateien im Fenster nachfragen.
    ask: bool,
    stop: Stop,
}

struct Fault(i64, String, Option<Value>);
fn fault(code: i64, m: impl Into<String>) -> Fault {
    Fault(code, m.into(), None)
}

impl Server {
    pub fn live(p: Poster) -> Self {
        Self { live: Some(p), ..Self::default() }
    }
    /// Client von einem anderen Rechner.
    pub fn guest(p: Poster, ask: bool, stop: Stop) -> Self {
        Self { own: None, live: Some(p), ask, stop }
    }
    fn exec(&mut self, name: &str, args: Value) -> Res<Out> {
        match &self.live {
            Some(p) => p.call(name, args, self.ask, &self.stop),
            None => exec(self.own.get_or_insert_with(|| Box::new(headless())), name, args),
        }
    }
    /// Antwort auf eine Zeile; Mitteilungen bleiben ohne Antwort.
    pub fn answer(&mut self, line: &str) -> Option<Value> {
        let Ok(q) = serde_json::from_str::<Value>(line) else {
            return Some(json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "Parse error"}}));
        };
        let id = q.get("id").cloned();
        let Some(method) = q["method"].as_str() else {
            return Some(json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32600, "message": "Invalid request"}}));
        };
        let id = id?;
        Some(match self.call(method, &q["params"]) {
            Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
            Err(Fault(code, message, data)) => {
                let mut e = json!({"code": code, "message": message});
                if let Some(d) = data {
                    e["data"] = d;
                }
                json!({"jsonrpc": "2.0", "id": id, "error": e})
            }
        })
    }
    fn call(&mut self, method: &str, p: &Value) -> Result<Value, Fault> {
        let me = json!({"name": "pixelflop", "title": "PixelFlop", "version": env!("CARGO_PKG_VERSION")});
        let version = p["_meta"][VERSION].as_str();
        if let Some(v) = version.filter(|v| *v != MODERN) {
            return Err(Fault(-32022, "Unsupported protocol version".into(), Some(json!({"supported": [MODERN], "requested": v}))));
        }
        let mut r = match method {
            "initialize" => {
                let v = p["protocolVersion"].as_str().filter(|v| LEGACY.contains(v)).unwrap_or(LEGACY[0]);
                return Ok(json!({"protocolVersion": v, "capabilities": {"tools": {}}, "serverInfo": me, "instructions": INTRO}));
            }
            "ping" => return Ok(json!({})),
            "server/discover" => json!({"supportedVersions": [MODERN], "capabilities": {"tools": {}}, "instructions": INTRO, "ttlMs": 3_600_000, "cacheScope": "public"}),
            "tools/list" => {
                let mut r = json!({"tools": tools()});
                if version.is_some() {
                    (r["ttlMs"], r["cacheScope"]) = (3_600_000.into(), "public".into());
                }
                r
            }
            "tools/call" => {
                let name = p["name"].as_str().unwrap_or_default();
                if !is_tool(name) {
                    return Err(fault(-32602, format!("Unknown tool: {name}")));
                }
                let args = p.get("arguments").cloned().unwrap_or_else(|| json!({}));
                match self.exec(name, args) {
                    Ok(Out::Json(v)) => json!({"content": [{"type": "text", "text": v.to_string()}], "structuredContent": v, "isError": false}),
                    Ok(Out::Image(b)) => json!({"content": [{"type": "image", "data": base64(&b), "mimeType": "image/png"}], "isError": false}),
                    Err(e) => json!({"content": [{"type": "text", "text": e}], "isError": true}),
                }
            }
            _ => return Err(fault(-32601, format!("Method not found: {method}"))),
        };
        if version.is_some() || method == "server/discover" {
            r["resultType"] = "complete".into();
            r["_meta"] = json!({"io.modelcontextprotocol/serverInfo": me});
        }
        Ok(r)
    }
}

/// Führt ein Werkzeug am Programm aus.
pub fn exec(app: &mut App, name: &str, args: Value) -> Res<Out> {
    tool(&mut Remote::on(app), name, args)
}
pub fn is_tool(name: &str) -> bool {
    TOOLS.iter().any(|t| t.0 == name)
}
/// Namen aller Werkzeuge und welche Nummer sie zuerst erwarten: `document`, `model` oder keine.
pub fn tool_names() -> impl Iterator<Item = (&'static str, Option<&'static str>)> {
    TOOLS.iter().map(|t| (t.0, t.2.first().filter(|a| [DOC.0, MODEL.0].contains(&a.0)).map(|a| a.0.trim_end_matches('*'))))
}

pub fn unbase64(s: &str) -> Option<Vec<u8>> {
    let mut o = Vec::with_capacity(s.len() / 4 * 3);
    let (mut v, mut n) = (0u32, 0);
    for c in s.bytes() {
        let d = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b'\n' | b'\r' | b' ' => continue,
            _ => return None,
        };
        v = v << 6 | d as u32;
        n += 6;
        if n >= 8 {
            n -= 8;
            o.push((v >> n) as u8);
        }
    }
    Some(o)
}
pub fn base64(d: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(d.len().div_ceil(3) * 4);
    for c in d.chunks(3) {
        let v = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            s.push(if i <= c.len() { A[(v >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    s
}

#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    Json(Value),
    Image(Vec<u8>),
}

/// Name, Beschreibung, Angaben, nur lesend. `*` kennzeichnet Pflichtangaben.
type Row = (&'static str, &'static str, &'static [(&'static str, &'static str, &'static str)], bool);
const DOC: (&str, &str, &str) = ("document*", "integer", "Number of the open image");
const MODEL: (&str, &str, &str) = ("model*", "integer", "Number of the open model");
const LAYER: (&str, &str, &str) = ("layer", "integer", "Layer id from describe_image; default is the active layer");
#[rustfmt::skip]
const TOOLS: &[Row] = &[
    ("open_image", "Open an image file (PNG, JPEG, TIFF, WebP, PSD, PSB, Krita, OpenRaster, XCF, SVG, EXR, HDR, PixelFlop projects and more). Returns the document number and its layers.",
        &[("path*", "string", "Path of the file")], true),
    ("new_image", "Create a new image.",
        &[("width*", "integer", "Pixels"), ("height*", "integer", "Pixels"), ("background", "string", "Color; transparent if omitted"), ("mode", "string:Rgb|Gray|Cmyk|Lab", "Color mode, default Rgb"), ("depth", "integer:8|16|32", "Bits per channel, default 8"), ("dpi", "number", "Default 72"), ("name", "string", "")], false),
    ("list_images", "List the open images.", &[], true),
    ("describe_image", "Size, color mode, selection and all layers (topmost first) with id, type, bounds [x, y, width, height], opacity and blend mode.", &[DOC], true),
    ("view_image", "Render the image, or a single layer, as a PNG to look at.",
        &[DOC, ("max_size", "integer", "Longest side in pixels, default 1024"), ("layer", "integer", "Only this layer"), ("region", "rect", "Only this part: [x, y, width, height]")], true),
    ("list_options", "List valid values: commands for run_command, filters and adjustments with their parameters, blend modes, fonts, saved actions, painting tools, examples of the steps that run_steps accepts, or for 3D models examples of all features and sketch shapes, or ready surfaces for set_body.",
        &[("kind*", "string:commands|filters|adjustments|blend_modes|fonts|actions|paint_tools|steps|features|shapes|surfaces", "")], true),
    ("run_command", "Run a menu command on the image, such as Flatten, Inverse, FlipH, Undo or NewLayer. See list_options.",
        &[DOC, ("command*", "string", "Command id"), LAYER], false),
    ("run_steps", "Run several steps in order, in the same form that recorded actions use. See list_options with kind steps for examples. Stops at the first step that fails; earlier steps stay applied.",
        &[DOC, ("steps*", "steps", "Steps")], false),
    ("play_action", "Play a saved action.", &[DOC, ("action*", "string", "Name")], false),
    ("apply_filter", "Apply a filter to the layer, limited to the selection if there is one.",
        &[DOC, ("filter*", "string", "Filter id from list_options"), ("values", "object", "Parameter names and values; defaults for the rest"), LAYER], false),
    ("add_adjustment", "Add a non-destructive adjustment layer above the layer, or change the pixels directly.",
        &[DOC, ("adjustment*", "string", "Adjustment id from list_options"), ("values", "object", "Values that differ from the defaults"), ("direct", "boolean", "Change the pixels of the layer instead of adding a layer"), LAYER], false),
    ("add_text", "Add an editable text layer. x and y are the top left corner of the visible text.",
        &[DOC, ("text*", "string", ""), ("x*", "number", ""), ("y*", "number", ""), ("size", "number", "Font size in pixels, default 48"), ("color", "string", "Default black"), ("font", "string", "Font family"), ("bold", "boolean", ""), ("italic", "boolean", ""), ("align", "string:Left|Center|Right|Justify", ""), ("box_width", "number", "Wrap text at this width")], false),
    ("add_shape", "Add an editable shape layer.",
        &[DOC, ("shape*", "string:rectangle|ellipse|triangle|polygon|star|line|arrow|heart|bubble", ""), ("rect*", "rect", "[x, y, width, height]"), ("fill", "string", "Fill color; default black unless a stroke is given"), ("stroke", "string", "Outline color"), ("stroke_width", "number", "Default 4"), ("radius", "number", "Corner radius of rectangles"), ("sides", "integer", "Corners of polygons and stars")], false),
    ("place_image", "Insert an image file as a new layer.",
        &[DOC, ("path*", "string", ""), ("x", "integer", "Default centered"), ("y", "integer", "Default centered"), ("width", "integer", "Scale to this width"), ("name", "string", "")], false),
    ("set_layer", "Change a layer: name, visibility, opacity, blend mode, clipping, position, or make it the active layer.",
        &[DOC, ("layer*", "integer", ""), ("name", "string", ""), ("visible", "boolean", ""), ("opacity", "number", "0 to 1"), ("blend", "string", "Blend mode id"), ("clipped", "boolean", "Clip to the layer below"), ("move_x", "integer", "Shift right by pixels"), ("move_y", "integer", "Shift down by pixels"), ("delete", "boolean", "Delete the layer")], false),
    ("select", "Select an area. Painting, filters and fills then only affect it. Use run_command with Deselect to clear it.",
        &[DOC, ("shape", "string:rectangle|ellipse", "Default rectangle"), ("rect*", "rect", "[x, y, width, height]"), ("mode", "string:Replace|Add|Subtract|Intersect", ""), ("feather", "number", "Soft edge in pixels")], false),
    ("fill", "Fill the selection, or the whole layer, with a color.", &[DOC, ("color*", "string", ""), ("opacity", "number", "0 to 1"), LAYER], false),
    ("paint", "Paint a stroke with a painting tool along points.",
        &[DOC, ("points*", "points", "[[x, y], …] or [[x, y, pressure], …] with pressure 0 to 1"), ("tool", "string", "Default Brush; see list_options"), ("color", "string", "Default black"), ("size", "number", "Diameter, default 20"), ("hardness", "number", "0 to 1, default 0.8"), ("opacity", "number", "0 to 1"), ("on_mask", "boolean", "Paint on the layer mask"), ("source", "point", "[x, y] to copy from, for Stamp and Heal"), LAYER], false),
    ("resize_image", "Scale the image. With only one side given, the proportions stay.", &[DOC, ("width", "integer", ""), ("height", "integer", "")], false),
    ("crop_image", "Crop or extend the canvas to a rectangle.", &[DOC, ("rect*", "rect", "[x, y, width, height]")], false),
    ("undo", "Undo steps.", &[DOC, ("steps", "integer", "Default 1")], false),
    ("save_image", "Save to a file. The extension decides the format; pfp, psd, psb, tiff, kra, ora and xcf keep layers.",
        &[DOC, ("path*", "string", ""), ("overwrite", "boolean", "Replace an existing file, default false"), ("quality", "integer", "JPEG quality 1 to 100, default 90"), ("depth", "integer:8|16|32", "Highest bit depth"), ("srgb", "boolean", "Convert colors to sRGB")], false),
    ("close_image", "Close an image without saving.", &[DOC], false),
    ("new_model", "Create an empty parametric 3D model for construction and 3D printing.", &[("name", "string", "")], false),
    ("open_model", "Open a 3D file: PixelFlop 3D model (pf3d), STEP, STL, 3MF, OBJ or GLB. Returns the model number.", &[("path*", "string", "Path of the file")], true),
    ("list_models", "List the open 3D models.", &[], true),
    ("describe_model", "Parameters, all steps, bodies with size, volume and weight, and the profiles and dimensions of the sketches.",
        &[MODEL, ("details", "boolean", "Also list faces and edges with a point on each, to refer to them in features, and for each step which steps it needs")], true),
    ("view_model", "Render the model as a PNG to look at.",
        &[MODEL, ("view", "string:current|iso|iso_back|front|back|left|right|top|bottom", "Default current"), ("max_size", "integer", "Width in pixels, default 1024")], true),
    ("add_sketch", "Draw closed shapes on a plane, as the base for features. A shape inside another one becomes a hole. Sizes may be expressions with parameters and then follow them. See list_options with kind shapes.",
        &[MODEL, ("plane", "any", "\"xy\" (default, the print bed), \"xz\", \"yz\", the step number of a plane, or {\"at\": [x, y, z]} for a flat face at this point. On xz and yz, y of the sketch is up"), ("shapes*", "steps", "Shapes, coordinates in mm on the plane"), ("name", "string", "")], false),
    ("add_feature", "Add a step that builds or changes bodies: extrude, revolve, sweep, loft, primitive, hole, fillet, chamfer, shell, pattern, mirror and more. Surfaces without thickness come from skin_pull, skin_turn, skin_sweep, skin_loft and skin_fill; stitch or thicken turns them into bodies. Soft organic shapes come from cage, a simple shape with edits, and clay, brush strokes on a body. See list_options with kind features for the form of each. Faces and edges are given by a point on them. If the step fails, the model stays as it was.",
        &[MODEL, ("feature*", "object", "Feature with its type"), ("name", "string", "")], false),
    ("edit_step", "Change, rename, suppress or delete an earlier step; later steps are recalculated.",
        &[MODEL, ("step*", "integer", "Step number"), ("changes", "object", "Only the values that change, directly by name, for example {\"r\": 3} or {\"extent\": {\"dist\": \"82\"}}, without type or feature around them. For a sketch {\"dimension number\": value}"), ("name", "string", ""), ("suppress", "boolean", ""), ("delete", "boolean", "")], false),
    ("arrange_steps", "Work on several steps of the timeline at once: move them, put them into a named group, give them a color label, suppress, copy or delete them. A step never moves before one it needs; the answer then names both and nothing changes.",
        &[MODEL, ("step_numbers*", "integers", "Steps from describe_model"), ("after", "integer", "Move them behind this step, 0 for the start"), ("group", "string", "Name of a new or existing group; empty takes them out"), ("color", "string", "Color label #rrggbb; empty removes it"), ("suppress", "boolean", ""), ("copy", "boolean", "Insert copies at the end"), ("delete", "boolean", "Refused if later steps would fail, they are listed then"), ("dependents", "boolean", "With delete: also delete the steps that would fail")], false),
    ("set_parameter", "Create or change a named size that expressions can use, such as width or wall.",
        &[MODEL, ("name*", "string", ""), ("value", "string", "Number or expression, for example 40, 2.5 cm or width / 2"), ("note", "string", ""), ("delete", "boolean", "")], false),
    ("set_body", "Name, color, material or visibility of a body.",
        &[MODEL, ("body*", "pair", "Body from describe_model"), ("name", "string", ""), ("color", "string", "#rrggbb"), ("material", "string", "Such as PLA, PETG, ABS or Steel"), ("visible", "boolean", ""), ("surface", "string", "Ready surface from list_options with kind surfaces, such as Oak or Chrome; sets color, gloss and texture"), ("gloss", "number", "0 to 1"), ("metal", "boolean", ""), ("transparency", "number", "0 to 1"), ("texture", "string:wood|brushed|turned|sunburst|pearled|striped|carbon|fabric|concrete|marble|checker|layers|leather|granite|bricks|tiles|planks|shingles", ""), ("texture_size", "number", "Size of one tile in mm")], false),
    ("set_building", "Storeys and rooms of a building. Walls come from add_sketch and the wall feature, slabs, roofs, stairs and furniture from add_feature. add_storey puts a new storey on the topmost walls, draw on it with the plane {\"made\": storey}. Returns all storeys and rooms with their areas.",
        &[MODEL, ("add_storey", "boolean", ""), ("copy_walls", "boolean", "The new storey starts with the same walls, default true"), ("slab", "string", "Thickness of the slab in between if there is none yet, default 200, 0 for none"), ("name", "string", "Name of the new or given storey"), ("storey", "integer", "Existing storey to name, 0 is the ground floor"), ("rooms", "steps", "[{\"at\": [x, y, z] inside the room, \"name\": \"Kitchen\"}]")], false),
    ("check_model", "Check for 3D printing: watertight, overhangs, thinnest wall, print bed contact, printer size and overlapping bodies.", &[MODEL], true),
    ("to_relief", "Turn an open image into a printable relief in a new model; bright areas become high.",
        &[DOC, ("width", "string", "Width in mm"), ("base", "string", "Thickness of the plate in mm"), ("height", "string", "Height of the relief in mm")], false),
    ("undo_model", "Undo steps in a model.", &[MODEL, ("steps", "integer", "Default 1")], false),
    ("save_model", "Save to a file. The extension decides: pf3d stays editable; step is for CAD programs; stl, 3mf, obj and ply are for printing; glb is for websites and games, usdz and usda for rendering programs and phone previews; zip writes a URDF robot model with components and joints for simulators; pdf writes all drawings; dxf and svg write the first drawing, or the last sketch if there is none.",
        &[MODEL, ("path*", "string", ""), ("overwrite", "boolean", "Replace an existing file, default false"), ("body", "pair", "Only this body"), ("drawing", "integer", "Only this drawing, for pdf, dxf and svg; 0 for the last sketch")], false),
    ("add_drawing", "Create a technical drawing of the model: a sheet with front, top, side and pictorial view, title block and, if wanted, dimensions. Returns the drawing number, the views and all marks.",
        &[MODEL, ("name", "string", ""), ("setup", "object", "{\"paper\": \"A3\" or \"A4 portrait\", \"scale\": \"1:2\", \"first\": true for first angle projection, \"border\": \"fields|plain|none\", \"block\": \"full|small|none\", \"digits\": 2, \"text\": 3.5, \"fields\": {\"title\", \"number\", \"company\", \"author\", \"checked\", \"date\", \"material\", \"revision\", \"general\", \"surface\"}}"), ("auto", "strings", "Marks to add at once: sizes, center_lines, holes, balloons; default the first three")], false),
    ("describe_drawing", "Setup, views, marks and the points of each view of a drawing. Positions in a view are in mm of the model, for example x and z in a front view; positions on paper are in mm from the lower left corner.", &[MODEL, ("drawing*", "integer", "Number from add_drawing or describe_model")], true),
    ("view_drawing", "See a drawing as an image.", &[MODEL, ("drawing*", "integer", ""), ("max_size", "integer", "Longest side in pixels, default 1600")], true),
    ("edit_drawing", "Change a drawing: sheet, views, dimensions and symbols. Look at it with view_drawing afterwards.",
        &[MODEL, ("drawing*", "integer", ""), ("name", "string", ""), ("setup", "object", "Values that change, as in add_drawing"), ("table", "boolean", "Show the parts list"),
          ("views", "steps", "New: {\"direction\": \"front|back|left|right|top|bottom|iso\"} or {\"from\": view} or {\"plan\": height of the horizontal cut in mm, for floor plans} or {\"section\": view, \"line\": [[x, y], …], \"flip\": false} or {\"detail\": view, \"center\": [x, y], \"radius\": r}, each with \"at\": [x, y] on paper and optional scale, label, hidden_lines. Change: {\"view\": number, \"at\", \"scale\", \"label\", \"hidden_lines\", \"smooth_lines\", \"delete\"}"),
          ("marks", "steps", "New: {\"type\": \"dimension|center_line|note|roughness|weld|tolerance|datum|balloon\", \"view\": number, \"on\": [[x, y]] near an edge, circle or point, two of them for a distance or angle, \"at\": [x, y] of the text on paper relative to the middle of the view, \"values\": {…}}. A dimension takes values such as {\"text\": {\"before\": \"4x \", \"tol\": {\"even\": 0.1} or {\"limits\": [0.1, -0.1]} or {\"fit\": \"H7\"}}}, a note {\"text\": \"…\"}. Change: {\"mark\": number, \"at\", \"values\", \"delete\"}"),
          ("auto", "strings", "Add what is missing: sizes, center_lines, holes, balloons"), ("delete", "boolean", "Delete the drawing")], false),
    ("set_component", "Assemblies: group bodies into a component that moves as one, copy a component, or change one. Bodies and features stay in the position in which they were modeled; the component is moved as a whole.",
        &[MODEL, ("component", "integer", "Component to change; omit to create one"), ("bodies", "pairs", "Bodies for a new component, each as its own pair [step, index] from describe_model, for example [[2, 0], [7, 0]]"), ("copy_of", "integer", "Create a copy that always follows this component"), ("name", "string", ""), ("position", "numbers", "Shift [x, y, z] in mm, numbers or expressions"), ("rotation", "numbers", "Angles about x, y and z in degrees"), ("fixed", "boolean", "Does not move with joints"), ("visible", "boolean", ""), ("delete", "boolean", "Dissolve the component, bodies stay")], false),
    ("cut_list", "Cut list of all frame members and pipes: section, length, cut angles, quantity, weight and bend table, spread over stock bars, and the length of all welds.",
        &[MODEL, ("bar", "number", "Length of a stock bar in mm"), ("kerf", "number", "Width of the saw cut in mm")], true),
    ("flat_pattern", "Lay a bent sheet metal body or a plate out flat: size, cut length and bend lines. With a path it is saved as dxf or svg with separate layers for cuts and bends.",
        &[MODEL, ("body*", "pair", "Body from describe_model"), ("k", "number", "K-factor from 0 to 1, default 0.44"), ("path", "string", "Optional dxf or svg file"), ("overwrite", "boolean", "Replace an existing file, default false")], false),
    ("nest_parts", "Arrange flat bodies on sheets to save material, separately for each material and thickness. With a path each sheet is saved as dxf or svg.",
        &[MODEL, ("bodies", "pairs", "Default all visible bodies"), ("copies", "integer", "How many of each, default 1"), ("sheet", "numbers", "Sheet size [width, height] in mm"), ("gap", "number", "Distance between parts in mm"), ("margin", "number", "Distance to the edge in mm"), ("turns", "integer", "Allowed rotations per full turn: 1 none, 2, 4, 8 …"), ("k", "number", "K-factor from 0 to 1"), ("path", "string", "Optional dxf or svg file; several sheets are numbered"), ("overwrite", "boolean", "Replace existing files, default false")], false),
    ("mill_part", "Plan milling of a body from one side: tool paths, time, and a simulation of what is removed, cut too deep or left standing. With a path the G-code is saved. Always tell the user to check the paths before running a machine.",
        &[MODEL, ("body", "pair", "Default the first visible body"), ("operations", "steps", "In order: {\"work\": \"face|rough|pocket|outside|inside|drill|finish\", \"tool\": number, \"leave\": mm, \"tabs\": count, \"tab\": [width, height], \"angle\": degrees, \"peck\": mm, \"faces\": [[x, y, z]] on the faces meant, default all that fit}. Default rough, pocket, drill, outside"), ("tools", "steps", "Replaces the tool table: {\"num\": 1, \"kind\": \"flat|ball|vee|drill\", \"d\": 6, \"angle\": tip angle, \"len\": 25, \"rpm\": 18000, \"feed\": 1200, \"plunge\": 300, \"step\": depth per pass, \"over\": 0.4}"), ("settings", "object", "Values that differ: {\"stock\": [sides, top, bottom] extra mm, \"zero\": \"corner|center|model\", \"bed\": z = 0 at the bottom, \"up\": \"+z\", \"safe\": 5, \"climb\": true, \"coolant\": false, \"post\": \"grbl|linux_cnc|iso|marlin\"}"), ("path", "string", "Optional file for the G-code"), ("overwrite", "boolean", "Replace an existing file, default false")], false),
    ("slice_model", "Slice bodies into layers for a filament printer: layers, time and filament. With a path the print file (G-code) is saved. The settings used are returned.",
        &[MODEL, ("bodies", "pairs", "Default all visible bodies"), ("settings", "object", "Values that differ from the user's printer settings, for example {\"layer\": 0.2, \"walls\": 3, \"top\": 5, \"bottom\": 4, \"infill\": 15, \"fill\": \"gyroid|grid|triangles|lines|rings\", \"support\": true, \"brim\": 5, \"temp\": 210, \"bed_temp\": 60, \"bed\": [220, 220, 250], \"up\": \"+z\", \"flavor\": \"marlin|klipper|rep_rap\"}"), ("path", "string", "Optional gcode file"), ("overwrite", "boolean", "Replace an existing file, default false")], false),
    ("laser_cut", "Cut flat bodies, spread over sheets, or sketches with a laser or cutting plotter: order of cuts, length and time. The cut width is compensated. With a path each sheet is saved.",
        &[MODEL, ("bodies", "pairs", "Default all visible bodies"), ("sketches", "integers", "Cut these sketches instead of bodies"), ("copies", "integer", "How many of each body, default 1"), ("sheet", "numbers", "Sheet size [width, height] in mm"), ("gap", "number", "Distance between parts in mm"), ("margin", "number", "Distance to the edge in mm"), ("score_bends", "boolean", "Score bend lines, default true"), ("settings", "object", "Values that differ from the user's machine settings, for example {\"out\": \"grbl|marlin|hpgl|svg|dxf\", \"kerf\": 0.15, \"power\": 80, \"speed\": 600, \"passes\": 1, \"mark_power\": 20, \"mark_speed\": 2000, \"lead\": 0, \"over\": 0, \"knife\": 0}"), ("path", "string", "Optional file; several sheets are numbered"), ("overwrite", "boolean", "Replace existing files, default false")], false),
    ("analyze_part", "Estimate stress and deflection, temperatures, or natural frequencies of a body, or find a lighter shape. The material comes from the body, see set_body. Results are approximations, not a proof of safety.",
        &[MODEL, ("body", "pair", "Default the first visible body"), ("kind*", "string:load|heat|modes|save", "save finds the stiffest shape with less material"), ("holds", "steps", "Where it is held: {\"faces\": [[x, y, z]], \"axes\": [true, true, true] directions that are blocked}"), ("loads", "steps", "{\"faces\": [[x, y, z]], and one of \"force\": [x, y, z] in N, \"pressure\": MPa, \"torque\": [x, y, z] in N·m}"), ("heat", "steps", "{\"faces\": [[x, y, z]], omit for all around, and one of \"temperature\": °C, \"watts\": W, \"air\": [W/(m²·K), °C]}"), ("gravity", "numbers", "[x, y, z] in m/s², default none"), ("cells", "integer", "Number of small blocks, more is finer and slower"), ("modes", "integer", "How many frequencies, default 6"), ("keep", "number", "For save: part of the volume to keep, default 0.4"), ("rib", "number", "For save: smallest rib in mm"), ("add_body", "boolean", "For save: add the lighter shape as a body and hide the old one")], false),
    ("add_joint", "Connect two components so that one can move against the other. The axis of the joint is the axis of a hole or round edge, or the normal of a flat face. Points are given in the position in which the bodies were modeled.",
        &[MODEL, ("way*", "string:rigid|turn|slide|cylinder|ball", "Kind of motion"), ("moving*", "object", "Spot on the moving part: {\"body\": [n, n], \"face\": [x, y, z]} or with edge instead of face"), ("against*", "object", "Matching spot on the other part"), ("keep", "boolean", "Leave the parts where they are instead of bringing both spots together, default false"), ("name", "string", "")], false),
    ("set_joint", "Move a joint, limit it, drive it from another joint, or delete it.",
        &[MODEL, ("joint*", "integer", "Joint from describe_model"), ("values", "numbers", "Position: angle in degrees or travel in mm, numbers or expressions"), ("min", "numbers", "Lowest values, null for none"), ("max", "numbers", "Highest values, null for none"), ("follow", "integer", "Joint that drives this one"), ("ratio", "string", "Factor to the driving joint, for example -20/40 for gears"), ("name", "string", ""), ("suppress", "boolean", ""), ("delete", "boolean", "")], false),
    ("sweep_joint", "Move a joint through its range from its current position in both directions and report where bodies first touch or come closer than a clearance. The joint itself stays where it is.",
        &[MODEL, ("joint*", "integer", "Joint from describe_model"), ("axis", "integer", "Which motion of the joint, 0 (default) is the first"), ("range", "numbers", "[from, to] in degrees or mm, default its limits or a full turn"), ("clearance", "number", "Smallest allowed distance in mm, default 0 only looks for contact"), ("set_limits", "boolean", "Use the free range as limits of the joint")], false),
    ("bolt_holes", "Find places where holes of several bodies line up and suggest a matching screw, washers and nut. With add they are inserted as steps.",
        &[MODEL, ("bodies", "pairs", "Only between these bodies, default all visible ones"), ("head", "string:socket|hex", "Head where no countersink decides it, default socket"), ("washers", "boolean", "Default true, where there is room"), ("add", "boolean", "Insert the suggested parts"), ("only", "integers", "Insert only these places"), ("thread", "boolean", "Real threads instead of smooth ones, slower")], false),
    ("parts_list", "Parts list with quantity, material, weight and size.", &[MODEL], true),
    ("set_variant", "Keep several versions of a model as a table of parameter values, and switch between them.",
        &[MODEL, ("name*", "string", "Name of the variant"), ("values", "object", "Parameter names and values"), ("use", "boolean", "Apply this variant to the model"), ("delete", "boolean", "")], false),
    ("render_model", "Render a realistic picture with light, shadows, reflections and textures. Returns a PNG, or writes it if a path is given.",
        &[MODEL, ("view", "string:current|iso|iso_back|front|back|left|right|top|bottom", "Default current"), ("camera", "string", "Name of a saved view instead"), ("environment", "string:studio|sky|sunset|dark", ""), ("focal_length", "number", "Millimeters, default 42"), ("blur", "number", "Depth of field from 0 (all sharp) to 1"), ("focus", "numbers", "Sharp point [x, y, z]"), ("lights", "steps", "Own lights: {\"type\": \"area|point|spot\", \"direction\": degrees around z, \"height\": degrees, \"distance\" and \"size\": relative to the model, default 1.5 and 0.6, \"color\": \"#rrggbb\", \"strength\": 1, \"beam\": degrees for spot, \"aim\": [x, y, z]}"), ("sun", "numbers", "[direction, height] in degrees"), ("sunlight", "number", "Default 1, 0 for none"), ("environment_image", "string", "Panorama file hdr, exr, jpg or png used as surroundings"), ("environment_light", "number", "Default 1"), ("environment_turn", "number", "Degrees"), ("background", "string:meadow|concrete|planks|table|marble", "Realistic ground and surroundings the model stands on, independent of the light; default plain"), ("background_photo", "string", "Photo file behind the model instead"), ("background_scale", "number", "Default 1"), ("background_turn", "number", "Degrees"), ("background_blur", "number", "Blur in the distance from 0 to 1, default 0.4"), ("pixels", "integers", "[width, height], default [1024, 768]"), ("quality", "integer", "Samples per pixel, default 48"), ("smooth", "number", "Noise removal from 0 to 1, default 0.6"), ("layers", "boolean", "Open the picture in the image editor instead, split into background, shadow, reflection, color, gloss and depth, with a saved selection for each body"), ("transparent", "boolean", "No background"), ("path", "string", "Write a PNG file"), ("overwrite", "boolean", "")], false),
    ("line_drawing", "Draw the outline, edges and hidden lines of the view as editable vector layers in a new image. Returns its document number.",
        &[MODEL, ("view", "string:current|iso|iso_back|front|back|left|right|top|bottom", "Default current"), ("camera", "string", "Name of a saved view instead"), ("pixels", "integers", "[width, height], default [1920, 1280]"), ("line_width", "number", "Pixels, default 2.5"), ("hidden", "boolean", "Dashed hidden lines, default true"), ("soft", "boolean", "Also soft transitions between faces"), ("transparent", "boolean", "No white paper")], false),
    ("add_label", "Put a note, a dimension or a number on the model. It stays at its spot when the view turns or the body changes and also appears in rendered images and line drawings. With label an existing one is changed or deleted; describe_model lists them.",
        &[MODEL, ("kind", "string:text|size|number", "size measures between at and to"), ("at", "point", "[x, y, z]; snaps to a corner or circle center right there"), ("to", "point", "Second spot of a dimension"), ("text", "string", "For size leave out to show the measured length; {} inserts it"), ("offset", "point", "From the spot to the sign in mm; default away from the model"), ("color", "string", ""), ("size", "number", "1 is usual"), ("label", "integer", "Existing label"), ("visible", "boolean", ""), ("delete", "boolean", "")], false),
    ("save_animation", "Move the joints over time, turn the model or fly along saved views, and save it as an animated gif, webp or png.",
        &[MODEL, ("path*", "string", ""), ("keys", "steps", "[{\"joint\": number, \"time\": seconds, \"values\": [value]}]; omit to use the motion study in the model"), ("motion", "string:study|turntable|orbit|flight", "Default study. turntable: the object turns, camera and background stand still. orbit: the camera circles the fixed object. Joints with keys move in all of them"), ("cameras", "strings", "Saved views for the flight, default all"), ("back_to_start", "boolean", "The flight ends where it began"), ("seconds", "number", "Length"), ("swing", "boolean", "Forth and back"), ("fps", "integer", "Default 15"), ("pixels", "integers", "[width, height], default [640, 480]"), ("view", "string:current|iso|iso_back|front|back|left|right|top|bottom", "Default current"), ("render", "boolean", "With light and shadows as in render_model, slower"), ("quality", "integer", "Samples per pixel when rendering, default 24"), ("environment", "string:studio|sky|sunset|dark", ""), ("focal_length", "number", "Millimeters, default 42"), ("blur", "number", "Depth of field from 0 (all sharp) to 1"), ("focus", "numbers", "Sharp point [x, y, z]"), ("lights", "steps", "Own lights: {\"type\": \"area|point|spot\", \"direction\": degrees around z, \"height\": degrees, \"distance\" and \"size\": relative to the model, default 1.5 and 0.6, \"color\": \"#rrggbb\", \"strength\": 1, \"beam\": degrees for spot, \"aim\": [x, y, z]}"), ("sun", "numbers", "[direction, height] in degrees"), ("sunlight", "number", "Default 1, 0 for none"), ("environment_image", "string", "Panorama file hdr, exr, jpg or png used as surroundings"), ("environment_light", "number", "Default 1"), ("environment_turn", "number", "Degrees"), ("background", "string:meadow|concrete|planks|table|marble", "Realistic ground and surroundings the model stands on, independent of the light; default plain"), ("background_photo", "string", "Photo file behind the model instead"), ("background_scale", "number", "Default 1"), ("background_turn", "number", "Degrees"), ("background_blur", "number", "Blur in the distance from 0 to 1, default 0.4"), ("transparent", "boolean", ""), ("overwrite", "boolean", "")], false),
    ("close_model", "Close a model without saving.", &[MODEL], false),
    ("list_photos", "List the photos of a folder with stars, color label, keywords, capture time, camera, exposure and sharpness, and the detected bursts and exposure brackets.",
        &[("path*", "string", "Folder"), ("subfolders", "boolean", ""), ("find", "string", "Words in name, keywords or camera, or comparisons such as iso>800, f<2.8, mm>100, year=2025"), ("stars", "integer", "At least this many"), ("label", "string:none|red|yellow|green|blue|purple", ""), ("limit", "integer", "Default 200")], true),
    ("view_photo", "Look at a photo, camera raw files included, as it is currently developed.", &[("path*", "string", ""), ("max_size", "integer", "Longest side in pixels, default 1024")], true),
    ("mark_photos", "Rate, label, tag and develop photos. The originals stay unchanged; everything is kept in small files next to them.",
        &[("paths*", "strings", "Photos"), ("stars", "integer", "0 to 5"), ("label", "string:none|red|yellow|green|blue|purple", ""), ("reject", "boolean", ""), ("add_keywords", "strings", ""), ("remove_keywords", "strings", ""), ("title", "string", ""),
          ("develop", "object", "Develop values that change, such as {\"Exposure\": 0.5}; a wrong name returns the list of names"), ("areas", "steps", "Replaces all local areas, [] removes them. Positions run from [0, 0] top left to [1, 1] bottom right, sizes are fractions of the longer side: {\"type\": \"gradient\", \"from\": [x, y] full effect, \"to\": [x, y] none}, {\"type\": \"radial\", \"center\": [x, y], \"size\": [radius, radius], \"angle\": degrees} or {\"type\": \"brush\", \"points\": [[x, y], ...], \"width\": 0.1}; each with \"develop\": values added to those of the photo, and optional \"feather\": 0 to 100, \"invert\", \"edges\": follow edges in the photo, \"amount\": 0 to 1"), ("reset", "boolean", "Drop the develop settings first")], false),
    ("rename_photos", "Rename photos by a pattern. RAW and JPEG of the same shot keep the same name.",
        &[("paths*", "strings", "Photos in order"), ("pattern", "string", "Placeholders {name}, {nr}, {date}, {time}, {year}, {month}, {day}, {camera}, {title}; default {date}_{nr}"), ("start", "integer", "First number, default 1")], false),
    ("export_photos", "Write finished copies of photos with an output preset for web or print. Existing files are never replaced.",
        &[("paths*", "strings", "Photos"), ("preset", "string", "Name of the preset; a wrong name returns the list of presets"), ("folder", "string", "Default next to the originals"), ("size", "integer", "Longest side in pixels"), ("watermark", "string", "Text of a watermark"), ("pattern", "string", "File name, see rename_photos; default {name}"), ("start", "integer", "")], false),
];

pub fn tools() -> Vec<Value> {
    TOOLS
        .iter()
        .map(|(name, text, args, reads)| {
            let mut props = Map::new();
            let mut need = vec![];
            for (n, kind, about) in *args {
                let key = n.trim_end_matches('*');
                if n.ends_with('*') {
                    need.push(key);
                }
                let (base, values) = kind.split_once(':').map_or((*kind, None), |(a, b)| (a, Some(b)));
                let mut s = match base {
                    "rect" => json!({"type": "array", "items": {"type": "number"}, "minItems": 4, "maxItems": 4}),
                    "point" => json!({"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2}),
                    "points" => json!({"type": "array", "items": {"type": "array", "items": {"type": "number"}}}),
                    "steps" => json!({"type": "array", "items": {"type": "object"}}),
                    "pairs" => json!({"type": "array", "items": {"type": "array", "items": {"type": "integer"}}}),
                    "integers" => json!({"type": "array", "items": {"type": "integer"}}),
                    "numbers" => json!({"type": "array", "items": {"type": ["number", "string", "null"]}}),
                    "strings" => json!({"type": "array", "items": {"type": "string"}}),
                    "pair" => json!({"type": "array", "items": {"type": "integer"}, "minItems": 2, "maxItems": 2}),
                    // Manche Dienste verlangen immer einen Typ.
                    "any" => json!({"type": ["string", "integer", "object"]}),
                    b => json!({"type": b}),
                };
                let mut about = (*about).to_string();
                match values {
                    // Manche Modelle verstehen feste Werte nur bei Texten.
                    Some(v) if base == "integer" => about = format!("{} ({about})", v.replace('|', ", ")),
                    Some(v) => s["enum"] = v.split('|').collect(),
                    None => {}
                }
                if !about.is_empty() {
                    s["description"] = about.into();
                }
                props.insert(key.into(), s);
            }
            let writes = matches!(*name, "save_image" | "close_image" | "save_model" | "close_model" | "render_model" | "save_animation" | "flat_pattern" | "nest_parts" | "mill_part" | "slice_model" | "laser_cut" | "mark_photos" | "rename_photos" | "export_photos");
            json!({
                "name": name,
                "description": text,
                "inputSchema": {"type": "object", "properties": props, "required": need, "additionalProperties": false},
                "annotations": {"readOnlyHint": reads, "destructiveHint": writes, "openWorldHint": false},
            })
        })
        .collect()
}

pub fn color(s: &str) -> Res<[u8; 4]> {
    let h = s.trim().trim_start_matches('#');
    let bad = || format!("Not a color: {s}. Use #rrggbb or #rrggbbaa.");
    if !h.is_ascii() {
        return Err(bad());
    }
    let h = if h.len() == 3 { h.chars().flat_map(|c| [c, c]).collect() } else { h.to_string() };
    let v = u32::from_str_radix(&h, 16).map_err(|_| bad())?;
    match h.len() {
        6 => Ok((v << 8 | 255).to_be_bytes()),
        8 => Ok(v.to_be_bytes()),
        _ => Err(bad()),
    }
}
pub fn read<T: DeserializeOwned>(v: Value) -> Res<T> {
    serde_json::from_value(v).map_err(|e| format!("Invalid arguments: {e}"))
}
/// Ersetzt in den Vorgaben, was angegeben ist. Unbekannte Namen sind ein Fehler.
pub fn merge(base: &mut Value, with: Value) -> Res<()> {
    match (base, with) {
        (Value::Object(b), Value::Object(w)) => {
            for (k, v) in w {
                let names = b.keys().cloned().collect::<Vec<_>>().join(", ");
                let slot = b.get_mut(&k).ok_or_else(|| format!("Unknown value {k}. Known: {names}"))?;
                merge(slot, v)?;
            }
        }
        (b, w) => *b = w,
    }
    Ok(())
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Args {
    document: u64,
    path: PathBuf,
    width: Option<u32>,
    height: Option<u32>,
    background: Option<String>,
    mode: Option<String>,
    depth: Option<u8>,
    dpi: Option<f32>,
    name: Option<String>,
    max_size: Option<u32>,
    layer: Option<LayerId>,
    region: Option<[f32; 4]>,
    kind: String,
    command: String,
    steps: Value,
    action: String,
    filter: String,
    values: Option<Value>,
    adjustment: String,
    direct: bool,
    text: String,
    x: Option<f32>,
    y: Option<f32>,
    size: Option<f32>,
    color: Option<String>,
    font: Option<String>,
    bold: bool,
    italic: bool,
    align: Option<Align>,
    box_width: Option<f32>,
    shape: Option<String>,
    rect: Option<[f32; 4]>,
    fill: Option<String>,
    stroke: Option<String>,
    stroke_width: Option<f32>,
    radius: f32,
    sides: Option<u32>,
    visible: Option<bool>,
    opacity: Option<f32>,
    blend: Option<BlendMode>,
    clipped: Option<bool>,
    move_x: i32,
    move_y: i32,
    delete: bool,
    feather: f32,
    points: Vec<Vec<f32>>,
    tool: Option<String>,
    hardness: Option<f32>,
    on_mask: bool,
    source: Option<[f32; 2]>,
    overwrite: bool,
    quality: Option<u8>,
    srgb: bool,
}

fn tool(r: &mut Remote, name: &str, v: Value) -> Res<Out> {
    if let Some((_, _, args, _)) = TOOLS.iter().find(|t| t.0 == name) {
        let given = v.as_object().ok_or("Arguments must be an object")?;
        for (n, ..) in args.iter().filter(|a| a.0.ends_with('*')) {
            let n = n.trim_end_matches('*');
            if given.get(n).is_none_or(Value::is_null) {
                return Err(format!("Missing argument: {n}"));
            }
        }
        if let Some(k) = given.keys().find(|k| !args.iter().any(|a| a.0.trim_end_matches('*') == *k)) {
            return Err(format!("Unknown argument: {k}"));
        }
    }
    if crate::photos::tools::NAMES.contains(&name) {
        return crate::photos::tools::run(r.app, name, v);
    }
    if crate::cad::tools::NAMES.contains(&name) {
        return crate::cad::tools::run(r.app, name, v);
    }
    let a: Args = read(v)?;
    let doc = a.document;
    let ink = |c: &Option<String>| c.as_deref().map_or(Ok([0, 0, 0, 255]), color);
    if let (Some(id), true) = (a.layer, name != "view_image") {
        if r.doc(doc)?.layer(id).is_none() {
            return Err(format!("There is no layer {id}. See describe_image."));
        }
        if let Some(d) = r.app.by_uid(doc) {
            d.select_layer(id);
        }
    }
    match name {
        "open_image" => {
            let (uid, notes) = r.open(&a.path)?;
            let mut v = r.info(uid)?;
            if !notes.is_empty() {
                v["notes"] = notes.into();
            }
            return Ok(Out::Json(v));
        }
        "new_image" => {
            let (w, h) = (a.width.unwrap_or(0), a.height.unwrap_or(0));
            if !size_ok(w, h) {
                return Err("This size is not possible.".into());
            }
            let mode = match a.mode.as_deref() {
                None | Some("Rgb") => Mode::Rgb,
                Some("Gray") => Mode::Gray,
                Some("Cmyk") => Mode::Cmyk,
                Some("Lab") => Mode::Lab,
                Some(m) => return Err(format!("Unknown mode {m}")),
            };
            let depth = a.depth.unwrap_or(8);
            if ![8, 16, 32].contains(&depth) || depth == 32 && matches!(mode, Mode::Cmyk | Mode::Lab) {
                return Err("This bit depth is not possible.".into());
            }
            let bg = a.background.as_deref().map(color).transpose()?;
            let mut d = Document::new(w, h, a.dpi.unwrap_or(72.0).clamp(1.0, 10_000.0), None, if bg.is_some() { "Background" } else { "Layer 1" });
            d.set_depth(depth);
            d.color.mode = mode;
            d.color.profile = (mode != Mode::Rgb).then(|| default_for(mode));
            d.settle();
            if let Some(c) = bg {
                d.fill_active(c, 1.0);
            }
            let uid = r.add(d, a.name.unwrap_or_else(|| "Untitled".into()));
            return Ok(Out::Json(r.info(uid)?));
        }
        "list_images" => {
            let now = r.app.d().map(|d| d.uid);
            let v: Vec<Value> = r.app.docs.iter().map(|d| json!({"document": d.uid, "name": d.title, "width": d.doc.width, "height": d.doc.height, "unsaved_changes": d.dirty(), "current": Some(d.uid) == now})).collect();
            return Ok(Out::Json(json!({"images": v})));
        }
        "list_options" => return options(r, &a.kind).map(Out::Json),
        "view_image" => return r.view(doc, a.max_size.unwrap_or(1024), a.layer, a.region.map(|r| r.map(|v| v as i32))).map(Out::Image),
        "describe_image" => {}
        "run_command" => {
            let c = commands().into_iter().find(|c| c.key().eq_ignore_ascii_case(&a.command)).ok_or_else(|| format!("Unknown command {}. See list_options.", a.command))?;
            if matches!(c, Cmd::Undo | Cmd::Redo) {
                r.focus(doc)?;
                r.app.run(c);
            } else {
                r.run(doc, vec![Step::Cmd(c.key())])?;
            }
        }
        "run_steps" => r.run(doc, read(a.steps)?)?,
        "play_action" => {
            let act = r.app.actions.list.iter().find(|x| x.name.eq_ignore_ascii_case(&a.action)).cloned().ok_or("There is no such action. See list_options.")?;
            r.run(doc, act.steps())?;
        }
        "apply_filter" => {
            let f = filters::find(&a.filter).ok_or_else(|| format!("Unknown filter {}. See list_options.", a.filter))?;
            let mut v = filters::defaults(f);
            for (k, x) in a.values.as_ref().and_then(Value::as_object).into_iter().flatten() {
                let i = f.params.iter().position(|p| p.en.eq_ignore_ascii_case(k)).ok_or_else(|| format!("Unknown parameter {k}. Known: {}", f.params.iter().map(|p| p.en).collect::<Vec<_>>().join(", ")))?;
                v[i] = x.as_f64().ok_or_else(|| format!("{k} must be a number"))? as f32;
                v[i] = v[i].clamp(f.params[i].min, f.params[i].max);
            }
            r.run(doc, vec![Step::Op(Op::Filter { id: f.id.into(), v })])?;
        }
        "add_adjustment" => {
            let base = Adjustment::catalog().into_iter().find(|x| adjustment_id(x).eq_ignore_ascii_case(&a.adjustment)).ok_or_else(|| format!("Unknown adjustment {}. See list_options.", a.adjustment))?;
            let mut v = serde_json::to_value(&base).map_err(|e| e.to_string())?;
            if let (Some(w), Some(slot)) = (a.values, v.get_mut(adjustment_id(&base))) {
                merge(slot, w)?;
            }
            let x: Adjustment = read(v)?;
            let s = if a.direct { Step::Op(Op::Adjust(x)) } else { Step::Add { name: x.name(false).into(), kind: LayerKind::Adjustment(x) } };
            r.run(doc, vec![s])?;
        }
        "add_text" => {
            let mut s = TextSpec { text: a.text, size: a.size.unwrap_or(48.0).clamp(1.0, 5000.0), color: ink(&a.color)?, bold: a.bold, italic: a.italic, align: a.align.unwrap_or(Align::Left), box_width: a.box_width, ..Default::default() };
            if let Some(f) = a.font {
                s.family = pixelflop_core::text::families().iter().find(|x| x.eq_ignore_ascii_case(&f)).cloned().ok_or_else(|| format!("Font {f} is not installed. See list_options."))?;
            }
            let name = s.text.lines().next().unwrap_or("Text").chars().take(40).collect::<String>();
            let (x, y) = (a.x.unwrap_or(0.0), a.y.unwrap_or(0.0));
            r.edit(doc, "Text", |d| {
                let mut l = Layer::new(name, LayerKind::Text(s));
                l.rerender();
                let b = l.content_bounds();
                if b.is_empty() {
                    return Err("The text has no visible characters.".into());
                }
                l.translate(x.round() as i32 - b.x0, y.round() as i32 - b.y0);
                d.insert_above_active(l);
                Ok(())
            })?;
        }
        "add_shape" => {
            let [x, y, w, h] = a.rect.unwrap_or_default();
            let sides = a.sides.unwrap_or(5).clamp(3, 100);
            let what = a.shape.unwrap_or_default();
            let kind = match what.as_str() {
                "rectangle" => ShapeKind::Rect { radius: a.radius.max(0.0) },
                "ellipse" => ShapeKind::Ellipse,
                "triangle" => ShapeKind::Triangle,
                "polygon" => ShapeKind::Polygon { sides, inner: 1.0 },
                "star" => ShapeKind::Polygon { sides, inner: 0.45 },
                "line" => ShapeKind::Line,
                "arrow" => ShapeKind::Arrow,
                "heart" => ShapeKind::Heart,
                "bubble" => ShapeKind::Bubble,
                _ => return Err(format!("Unknown shape {what}")),
            };
            if !(w.abs() + h.abs()).is_finite() || (w <= 0.0 || h <= 0.0) && what != "line" {
                return Err("Width and height must be positive.".into());
            }
            let stroke = a.stroke.as_deref().map(color).transpose()?;
            let fill = if a.fill.is_none() && stroke.is_some() { None } else { Some(FillSpec::Solid(ink(&a.fill)?)) };
            let s = ShapeSpec { kind, w, h, matrix: [1.0, 0.0, 0.0, 1.0, x, y], fill, stroke, stroke_width: a.stroke_width.unwrap_or(4.0).max(0.0), stroke_pos: StrokePos::Center, dash: 0.0 };
            r.run(doc, vec![Step::Add { name: what, kind: LayerKind::Shape(s) }])?;
        }
        "place_image" => {
            r.focus(doc)?;
            let (from, _) = r.open(&a.path)?;
            let (img, setup) = r.app.d().map(|d| d.comp.output(&d.doc)).ok_or("")?;
            r.close(from)?;
            let img = match a.width.filter(|w| *w > 0 && *w != img.w) {
                Some(w) => {
                    let h = ((img.h as f64 * w as f64 / img.w as f64).round() as u32).max(1);
                    if !size_ok(w, h) {
                        return Err("This size is not possible.".into());
                    }
                    pixelflop_core::transform::resample(&img, w, h, Resample::Bicubic)
                }
                None => img,
            };
            let name = a.name.unwrap_or_else(|| a.path.file_stem().unwrap_or_default().to_string_lossy().into_owned());
            r.edit(doc, "Place", |d| {
                let p = d.take(&img, &setup.profile());
                let x = a.x.map_or((d.width as i32 - p.w as i32) / 2, |v| v as i32);
                let y = a.y.map_or((d.height as i32 - p.h as i32) / 2, |v| v as i32);
                d.insert_above_active(Layer::raster(name, p, x, y));
                Ok(())
            })?;
        }
        "set_layer" => {
            let id = a.layer.unwrap_or(0);
            if a.delete {
                r.run(doc, vec![Step::Cmd(Cmd::DelLayer.key())])?;
            } else if a.name.is_some() || a.visible.is_some() || a.opacity.is_some() || a.blend.is_some() || a.clipped.is_some() || (a.move_x, a.move_y) != (0, 0) {
                r.edit(doc, "Layer", |d| {
                    let l = d.layer_mut(id).ok_or("There is no such layer.")?;
                    if let Some(n) = a.name {
                        l.name = n;
                    }
                    l.visible = a.visible.unwrap_or(l.visible);
                    l.opacity = a.opacity.unwrap_or(l.opacity).clamp(0.0, 1.0);
                    if let Some(b) = a.blend {
                        if b == BlendMode::PassThrough && !l.is_group() {
                            return Err("PassThrough is only possible for groups.".into());
                        }
                        l.blend = b;
                    }
                    l.clip = a.clipped.unwrap_or(l.clip);
                    if (a.move_x, a.move_y) != (0, 0) {
                        if l.lock_position {
                            return Err("The position of this layer is locked.".into());
                        }
                        l.translate(a.move_x, a.move_y);
                    }
                    Ok(())
                })?;
            }
        }
        "select" => {
            let [x, y, w, h] = a.rect.unwrap_or_default();
            let mode: Combine = a.mode.map_or(Ok(Combine::Replace), |m| read(m.into()))?;
            let ellipse = match a.shape.as_deref() {
                None | Some("rectangle") => false,
                Some("ellipse") => true,
                Some(s) => return Err(format!("Unknown shape {s}")),
            };
            let mut s = vec![Step::Select { ellipse, rect: [x, y, x + w, y + h], mode }];
            if a.feather > 0.0 {
                s.push(Step::Modify { kind: crate::commands::Modify::Feather, px: a.feather });
            }
            r.run(doc, s)?;
        }
        "fill" => r.run(doc, vec![Step::Fill { color: ink(&a.color)?, opacity: a.opacity.unwrap_or(1.0).clamp(0.0, 1.0) }])?,
        "paint" => {
            let points: Vec<[f32; 3]> = a.points.iter().map(|p| if matches!(p.len(), 2 | 3) && p.iter().all(|v| v.is_finite()) { Ok([p[0], p[1], p.get(2).copied().unwrap_or(1.0).clamp(0.0, 1.0)]) } else { Err("Points are [x, y] or [x, y, pressure].".to_string()) }).collect::<Res<_>>()?;
            let first = points.first().copied().ok_or("At least one point is needed.")?;
            let tool = a.tool.unwrap_or_else(|| "Brush".into());
            let brush = Brush { size: a.size.unwrap_or(20.0).clamp(1.0, 5000.0), hardness: a.hardness.unwrap_or(0.8).clamp(0.0, 1.0), opacity: a.opacity.unwrap_or(1.0).clamp(0.0, 1.0), ..Default::default() };
            let s = Stroke { tool, brush, set: Default::default(), mask: a.on_mask, offset: a.source.map(|s| [s[0] - first[0], s[1] - first[1]]), points, pens: vec![] };
            let c = ink(&a.color)?;
            r.run(doc, vec![Step::Colors { fg: c, bg: [255; 4] }, Step::Paint(Box::new(s))])?;
        }
        "resize_image" => {
            let d = r.doc(doc)?;
            let (ow, oh, dpi) = (d.width as f64, d.height as f64, d.dpi);
            let (w, h) = match (a.width, a.height) {
                (Some(w), Some(h)) => (w, h),
                (Some(w), None) => (w, (w as f64 * oh / ow).round().max(1.0) as u32),
                (None, Some(h)) => ((h as f64 * ow / oh).round().max(1.0) as u32, h),
                _ => return Err("Give width or height.".into()),
            };
            if !size_ok(w, h) {
                return Err("This size is not possible.".into());
            }
            r.run(doc, vec![Step::ImageSize { w, h, dpi, how: Resample::Bicubic, fit: false }])?;
        }
        "crop_image" => {
            let [x, y, w, h] = a.rect.unwrap_or_default().map(|v| v.round() as i32);
            if w <= 0 || h <= 0 || !size_ok(w as u32, h as u32) || x.unsigned_abs().max(y.unsigned_abs()) > 1_000_000 {
                return Err("This rectangle is not possible.".into());
            }
            r.run(doc, vec![Step::Crop { rect: [x, y, x + w, y + h], delete: false }])?;
        }
        "undo" => {
            r.focus(doc)?;
            for _ in 0..a.steps.as_u64().unwrap_or(1).min(1000) {
                r.app.run(Cmd::Undo);
            }
        }
        "save_image" => {
            let dpi = r.doc(doc)?.dpi;
            let o = SaveOpts { overwrite: a.overwrite, flat: flat::ExportOptions { quality: a.quality.unwrap_or(90).clamp(1, 100), depth: a.depth.unwrap_or(32), srgb: a.srgb, dpi, ..Default::default() } };
            let notes = r.save(doc, &a.path, &o)?;
            return Ok(Out::Json(json!({"saved": std::path::absolute(&a.path).unwrap_or(a.path).display().to_string(), "notes": notes})));
        }
        "close_image" => {
            r.close(doc)?;
            return Ok(Out::Json(json!({"closed": doc})));
        }
        _ => return Err(format!("Unknown tool: {name}")),
    }
    r.info(doc).map(Out::Json)
}

fn options(r: &mut Remote, kind: &str) -> Res<Value> {
    Ok(match kind {
        "commands" => commands().iter().map(|c| json!({"id": c.key(), "name": c.name().trim_end_matches(['…', ' '])})).collect(),
        "filters" => FILTERS
            .iter()
            .map(|f| json!({"id": f.id, "name": f.en, "parameters": f.params.iter().map(|p| json!({"name": p.en, "min": p.min, "max": p.max, "default": p.default, "unit": p.unit})).collect::<Vec<_>>()}))
            .collect(),
        "adjustments" => Adjustment::catalog()
            .iter()
            .map(|a| {
                let id = adjustment_id(a);
                let v = serde_json::to_value(a).unwrap_or_default();
                json!({"id": id, "name": a.name(false), "defaults": v.get(&id).cloned()})
            })
            .collect(),
        "blend_modes" => BlendMode::ALL.iter().map(|b| json!(format!("{b:?}"))).collect(),
        "fonts" => pixelflop_core::text::families().iter().map(|f| json!(f)).collect(),
        "actions" => r.app.actions.list.iter().map(|a| json!(a.name)).collect(),
        "paint_tools" => Tool::ALL.iter().filter(|t| t.paints()).map(|t| json!({"id": format!("{t:?}"), "name": t.name()})).collect(),
        "steps" => {
            let black = [0, 0, 0, 255];
            let examples = [
                Step::Cmd(Cmd::Flatten.key()),
                Step::Colors { fg: black, bg: [255; 4] },
                Step::Fill { color: [255, 0, 0, 255], opacity: 1.0 },
                Step::Stroke { width: 4.0, color: black, pos: 1 },
                Step::Op(Op::Filter { id: "unsharp".into(), v: vec![60.0, 0.8, 2.0] }),
                Step::Op(Op::Adjust(Adjustment::BrightnessContrast { brightness: 10.0, contrast: 20.0 })),
                Step::ImageSize { w: 1920, h: 1920, dpi: 72.0, how: Resample::Lanczos, fit: true },
                Step::CanvasSize { w: 800, h: 600, anchor: 4 },
                Step::Rotate(15.0),
                Step::Crop { rect: [0, 0, 400, 300], delete: true },
                Step::Select { ellipse: false, rect: [10.0, 10.0, 200.0, 100.0], mode: Combine::Replace },
                Step::Layer("Background".into()),
                Step::Move(10, -5),
                Step::Style(Some(Box::default())),
                Step::Paint(Box::new(Stroke { tool: "Brush".into(), brush: Brush::default(), set: Default::default(), mask: false, offset: None, points: vec![[10.0, 10.0, 1.0], [100.0, 60.0, 1.0]], pens: vec![] })),
            ];
            examples.iter().map(|s| serde_json::to_value(s).unwrap_or_default()).collect()
        }
        "features" => crate::cad::tools::features(),
        "shapes" => crate::cad::tools::shapes(),
        "surfaces" => pixelflop_cad::coats::Sort::ALL.iter().map(|s| json!({"group": s.name(false), "names": pixelflop_cad::coats::COATS.iter().filter(|c| c.sort == *s).map(|c| c.en).collect::<Vec<_>>()})).collect(),
        _ => return Err(format!("Unknown kind {kind}")),
    })
    .map(|v: Value| json!({ kind: v }))
}
