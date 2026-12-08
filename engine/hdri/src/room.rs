//! The studio's room (`StudioParams::room`): a box round the camera that the
//! lights stand in and light, in place of the backdrop gradient.
//!
//! The camera is at the origin of the map's frame, `camera_height_m` above
//! the floor; the room's walls are planes at its width and depth (north is
//! -z, azimuth 0; east +x, azimuth 90), its ceiling a plane at its height. A
//! cyc cove rounds the floor into the back wall (the one at azimuth 0) or,
//! for "all", into every wall, and then rounds the corners between the walls
//! too, as a photographer's cyc does. Each view ray is cast once into that
//! shape (`Room::cast`): the planes analytically, a cove by bisecting its
//! distance between the box it rounds off and the planes.
//!
//! Every light stands in the room at its distance (`LightParams::distance_m`,
//! else 70 % of the way to the surface it faces), as large as the camera
//! sees it, facing the camera or its aim; a light placed in 3D (plan P1,
//! `LightParams::space`) stands where it is, facing its own way, its stand
//! under its middle. A light longer than a piece stands
//! in it as pieces, each such a light where that piece is seen (a long LED
//! tube or strip lights the room all along itself): a stroke's along its
//! centre line, any other's across its long side, on its face. Its light on
//! a surface is a Lambertian emitter's: `I0 cos(at the light) cos(at the
//! surface) / (r^2 + A / pi)`, where `I0` comes from what the map itself
//! draws of the light (its whole emission, past what hangs in front of it
//! and under the flags after it, `Studio::build_room`) and `A / pi` keeps a
//! surface right by a big softbox from blowing up, as a disc's own form
//! factor does. A grid and barn doors narrow its beam (`LightFx::beam`); its
//! gobo, when it casts onto the backdrop, patterns its pool (cast from its
//! middle: such a light stands whole). The light the room bounces round itself
//! is one even irradiance (`ambient`): what the lights put out, times the
//! room's mean albedo over its area and what that albedo absorbs. There are
//! no shadows in the room.
//!
//! The lights' light on the room's six flat surfaces is smooth (plan P3):
//! a light whose beam nothing shapes is a Lambertian face, whose irradiance
//! on a plane changes over about its distance from it. So each plane keeps a
//! grid of what those lights give it (`PlaneGrid`), its spacing GRID_SHARE
//! of the nearest such light's distance from the part of the plane it
//! lights, and a texel on the plane reads it bilinearly. Where a light's own
//! plane cuts the room's (behind its face it gives nothing, a crease no
//! blend follows), the cells the cut crosses add that light exactly. The
//! lights whose beam is shaped (a grid, barn doors, a spot's beam, a gobo
//! that casts: their pools have edges), the daylight's discs and every
//! surface off the planes (a cove, a stand, a grid pipe) sum the lights per
//! lookup, as before. A grid takes at most GRID_NODES_MAX nodes: the lights
//! that stand so close to a plane that its grid would need more are left out
//! of it and summed per lookup on that plane, exactly, nearest first until
//! the rest fit (said once in the log). The grids do not depend on the map's
//! width, so a light close to a wall costs a preview no more than summing per
//! texel.
//!
//! A glossy floor mirrors the room (cast again from the floor) and the
//! lights (`Mirror`), one light of the studio's list at a time (each alone
//! over black, under the flags after it). Each light is looked up where the
//! mirrored ray meets its own place in the room (`MirrorProxy`): the plane
//! its face stands on (a 2D light's facing the camera at its distance, a 3D
//! light's its face's), or for a stroke, whose pieces follow its line, a
//! sphere as far off as they stand. A planar floor's image of a light there
//! is the light seen from the mirrored eye, so where the floor's lobe is
//! narrow the light is drawn along the camera's direction to that point,
//! for the footprint the map's texel has there (a pattern filters its
//! picture over it), as sharp as the map draws it straight on. Where the
//! lobe is wide (a rough floor) a sharp drawing would need many draws per
//! texel to blur, so the light is read from an equirect of it alone blurred
//! through its summed-area table (`MirrorLayer`), its texel half the
//! narrowest lobe it serves and never finer than two of the map's texels
//! (or than MIRROR_LAYER_MAX wide; past MIRROR_LAYERS_MAX such lights, those
//! standing nearest one another share one), and the two hand over between
//! one and two of the layer's texels of lobe. So a light's mirror image lies where a
//! mirror shows it, and a floor point beyond a light (further from the
//! camera) shows none of it: its mirrored ray runs away from the light's
//! plane. Its Fresnel is a dielectric's (Schlick, F0 0.04), scaled by
//! `floor_gloss`.
//!
//! A room whose floor side is open (`RoomParams::open_floor`: a tunnel, a
//! bridge) stands on the scene's ground (`Ground`): its floor's albedo, gloss
//! and roughness are the ground's there, its road (an old file's room road
//! is moved onto the ground's by `HdriParams::clamp`) and what lies beside it.
//!
//! Open walls (plan P3, `RoomParams::open_walls`) are a tunnel's mouths: a
//! view ray that leaves the room through one sees the environment outside
//! (`sky`, the lightless copy a window filled with sky looks out at), and
//! so does the floor's mirror. The outside lights the room through them
//! (`Daylight`): each opening is a uniform area light the size of the
//! opening, its radiance the outside's mean seen through it (cosine weighted
//! over the half of the sky it faces, the discs left out), whose irradiance
//! on a surface is the rectangle's exact form factor (`Opening::on`, cut to
//! the half of the sky the surface faces), so the lip of a mouth sees half
//! its sky and the light falls off inward as in a real tunnel; and each
//! bright disc outside (the sun, the moon) shines straight in where a ray
//! from the surface toward it leaves through an open wall, so a low sun
//! lights a patch inside a tunnel's mouth with the opening's own edges. The
//! floor's mirror of a disc seen through an open wall is spread by the
//! floor's roughness, its energy kept (`Room::outside_mirrored`), and so is
//! the mirror image of the opening itself: the share of the floor's lobe
//! that leaves through it (`OnMouth::share`) shows the outside, the rest
//! the room beside it, and a rough floor reads the outside from a small
//! table of it blurred over its lobe (OUTSIDE_W). An open
//! wall takes no light and reflects none: its area counts in the bounce at
//! albedo 0. A cove under an open wall stays (the floor curves up there and
//! then opens: the opening starts above it), and the plan's corners next to
//! an open wall are square, so a mouth has no rounded jambs.
//!
//! An arched room (`RoomParams::arch`, a hangar) is one cross-section drawn along its length (arch.rs `ArchSection`):
//! the box with its ceiling replaced by a vault. The section is convex, so a ray leaves it at the nearer of the box's
//! exit and the arc's (one quadratic); its side walls are the box's east and west planes up to the springings, its
//! ends the north and south planes inside its outline, and the vault a seventh plane (VAULT) whose own coordinates are
//! the strip it rolls out to: (z, s), s round the arc. So its material, its light grid (a normal per row) and its
//! weathering work in flat metres as on any plane. Only its ends open; an open end's light is its outline's polygon
//! (`Opening::arch`) and the floor's mirror of it the outline's share of the floor's lobe. An end's outline (an open
//! one's edge against the outside, a closed one's crease) is looked at four times a texel where it crosses one
//! (`near_arch_end`). A box room has none of it.
//!
//! A roof (the rooftop plan's stage 1) opens its ceiling (`RoomSides::ceiling`) and stands its closed walls only as a
//! parapet (`RoomParams::parapet_m`): a ray that meets a wall over the parapet's top, or the ceiling, leaves as
//! through an open wall; the strip over each parapet and the open ceiling are openings like a mouth (their daylight,
//! the sun over the parapet), so the parapet throws its own shadow onto the floor; the open ceiling reflects nothing
//! in the bounce. The parapet is the walls' plane alone, unless it is given a thickness (`RoomParams::parapet_wall_m`):
//! then along each closed wall a body that thick stands in from its plane under a coping proud of its face, solid
//! parts as a deck's columns are. A roof's huts (`RoomParams::huts`: stair heads) are parts too, a box under a roof
//! slab with a door and a louvre drawn on their faces; a light standing high on a roof stands on a mast (MAST_FROM_M).
//! Under an open ceiling the floor's standing water is a wet film (`room_material::wet_patches`) and its mirror reads
//! a small light's blurred image through nested boxes (`Mirror::nested`).
//!
//! Stands (a pole and three legs under a light on the floor, a drop pipe over
//! one hung near the ceiling) and the ceiling's pipe grid are thin cylinders
//! drawn over the room with an analytic coverage, their edges faded over
//! one fixed width (`LINE_FOOT`), so every lookup draws the same room. They are dark metal lit as the room is.
//! So are the light fittings' bodies (`Housing`, a pattern light's housed tubes: pattern.rs `housings`): boxes
//! behind the lights' faces, their front face on the face, of their own albedo; the light's picture is drawn over
//! them. Each light's are kept in a grid over its face (`HousingGroup`), so a lookup finds the few its ray comes
//! near from the cells under its stretch through the face; for each of those in the cone round one, the nearest
//! approach of the ray to the box (15 pairs of its slabs' sides) and, where it is covered, the irradiance there
//! summed as a stand's is. A body whose light no stand holds and that hangs free under the ceiling hangs from two
//! steel wires near its ends (`Room::wires_of`); they belong to their body and are found through its cells.
//!
//! The floor, the walls and the ceiling are each a material (`RoomParams::floor_material` and the others,
//! room_material.rs) or their flat colour: a pattern round that colour, read in the plane's own metres at the
//! footprint the lookup's texel has there (`Room::foot`: its width over the way to the surface, stretched as the
//! surface turns away), worn by where it lies in the room. A cove blends the floor's into the wall's, a window's
//! reveal is the wall's material, and the floor's mirror reads the material's gloss. A material's mean is its
//! colour, so the bounce (the room's mean albedo) is the same with or without it.
use makepad_draw::*;
use makepad_render_material::ibl::{dir_to_equirect_uv, equirect_uv_to_dir, EnvMap};

use super::arch::{member_cover, ArchSection, Member, Truss, CORNERS_MAX as ARCH_CORNERS};
use super::image_light::SummedArea;
use super::patterns::{edge, fbm, gl, gn, h01, lod};
use super::params::{
    CoveWalls, RoomArch, RoomColumns, RoomHut, RoomParams, RoomWindow, ROOM_HUT_DOOR_M, ROOM_PURLIN_COLOR_DEFAULT, ROOM_RIB_COLOR_DEFAULT, ROOM_RIB_DEPTH_DEFAULT_M,
    ROOM_WEAR_DEFAULT, ROOM_WINDOW_DEPTH_M,
};
use super::room_marks::{Bays, Helipad, Marks};
use super::room_material::{self, RoomMaterial, Side, Surface, Weather};
use super::room_plant::{self, Plant, Shape};
use super::room_window::{Met, Paint, Styled};
use crate::light_model::FloorSolid;

/// The lights standing on 3D stands on the floor: their shadows on it and their stands in its mirror.
#[path = "room_standing.rs"]
mod standing;
use standing::Standing;
use crate::sky::luminance;

/// A mirror layer (`MirrorLayer`, a light's equirect for the wide lobes of a
/// rough floor) is at most this wide and at least MIRROR_LAYER_MIN (2:1).
/// Its texel is half the narrowest lobe it serves; a lobe finer than this
/// width's two texels is drawn directly instead, a little sharper than the
/// floor's roughness would make it (said in the log). Each layer costs a
/// draw of its light per texel and 24 bytes a texel, for every light the
/// floor mirrors: at 1024 that is 0.5 M draws and 12.6 MB a light, about
/// what a 1K bake of the lights costs.
const MIRROR_LAYER_MAX: usize = 1024;
const MIRROR_LAYER_MIN: usize = 64;
/// The most layers the floor's mirror keeps (`Room::with_mirror`): past it
/// the lights that want one and stand nearest one another share a layer,
/// summed and looked up at their places' mean, which the log says. Each
/// layer is a summed table of up to 12.6 MB, and a floor lookup whose lobe
/// is wide reads every layer; a light still draws its own sharp image where
/// the lobe is narrow, however many share its layer.
pub const MIRROR_LAYERS_MAX: usize = 32;
/// The outside a rough floor mirrors through an open wall is read, blurred
/// over the floor's lobe, from an equirect of it this wide (2:1, its discs
/// left out), padded half a turn each side so a lobe across its seam
/// reads both sides; a lobe within one of its texels reads the sky itself.
/// 128 is 2.8 degrees a texel: a lobe that wide (a floor rougher than about
/// 0.2) is that soft, and the table costs 16 384 lookups of the sky.
const OUTSIDE_W: usize = 128;
/// Under an open ceiling (a roof) the outside's table is this wide (0.7 degrees a texel): a wet deck's lobe there is
/// r.y of its height wide (`OPEN_ACROSS_UP`), a degree or so at a graze, so the skyline's towers stand in its image as
/// the dark streaks they are between the glow's; 128 averaged them into one flat colour. 131 072 lookups of the sky
/// once a bake (its padding copied), for a 2048 map or wider; a narrower map's table a quarter of its width.
const OUTSIDE_SKY_W: usize = 512;
/// The floor's lobes a mirror layer serves are found over this many view
/// directions round and down to the floor (`Room::mirror_lobes`).
const MIRROR_PROBE_W: usize = 128;
const MIRROR_PROBE_H: usize = 48;
/// A light with no distance of its own stands this share of the way to the surface it faces.
pub const DEFAULT_REACH: f32 = 0.7;
/// Stands, drop pipes and grid pipes: their radius in metres and their albedo.
const POLE_RADIUS: f32 = 0.02;
const LEG_RADIUS: f32 = 0.014;
const PIPE_RADIUS: f32 = 0.025;
const METAL_ALBEDO: f32 = 0.08;
const PIPE_ALBEDO: f32 = 0.06;
/// A hung fitting's suspension wires (`Room::with_housings`): a steel cable's radius and albedo (galvanised, lit as
/// the room is), how far in from its body's ends each hangs, at most this share of its half length, how far a body
/// must stand clear of every closed wall (else it is fixed to that wall) and the least gap above it (else it sits on
/// the ceiling or on the body above it) and under it (else it stands on the floor), metres.
const WIRE_RADIUS: f32 = 0.0015;
/// A round high-bay's drop pipe (`Housing::dome`): its radius; drawn as a wire is.
const DROP_PIPE_RADIUS: f32 = 0.02;
const WIRE_ALBEDO: f32 = 0.3;
const WIRE_INSET: f32 = 0.15;
const WIRE_INSET_SHARE: f32 = 0.4;
const WIRE_WALL_CLEAR: f32 = 0.15;
const WIRE_GAP: f32 = 0.03;
/// The width, in radians, over which a stand's or a pipe's edge fades: a
/// 2048 wide map's texel. One width for every lookup (a bake at any size,
/// its refined texels, the keyless copy), so they all draw the same room.
const LINE_FOOT: f32 = std::f32::consts::TAU / 2048.0;
/// The footprint, metres, a surface beside an opening is read at in the
/// floor's mirror of it (`Room::beside_mouth`): its materials' mean.
const BESIDE_MOUTH_FOOT: f32 = 1.0;
/// How far under the ceiling the grid hangs, metres.
const GRID_DROP: f32 = 0.08;
/// A light whose bottom is within this of the ceiling, or above this share of
/// the room's height, hangs from it (a drop pipe) instead of standing.
const HANG_GAP: f32 = 0.6;
const HANG_SHARE: f32 = 0.78;
/// A tripod's legs: where they meet the pole and how far out they reach, metres.
const LEG_TOP: f32 = 0.6;
const LEG_SPREAD: f32 = 0.5;
/// Under an open ceiling (a roof) a light whose bottom stands more than MAST_FROM_M over the floor is a floodlight on a
/// mast: one straight galvanised pole MAST_RADIUS thick from the floor up to it, no tripod (no stand reaches so high).
const MAST_FROM_M: f32 = 4.0;
const MAST_RADIUS: f32 = 0.07;
const MAST_ALBEDO: f32 = 0.3;
/// A parapet with a thickness (`RoomParams::parapet_wall_m`) under its coping: a precast cap COPING_DEEP_M deep that
/// stands COPING_PROUD_M proud of the parapet's face toward the floor (its underside a drip edge, lit from below only:
/// the dark line under the cap), its precast concrete COPING_LIGHTER than the cast wall.
const COPING_DEEP_M: f32 = 0.08;
const COPING_PROUD_M: f32 = 0.04;
const COPING_LIGHTER: f32 = 1.12;
/// The parapet's face under the coping's drip: a band this deep (m) in its shade, this much darker (the sky and the
/// lights over the roof reach it past the drip only from below the level).
const DRIP_SHADE_M: f32 = 0.05;
const DRIP_SHADE: f32 = 0.45;
/// A hut's roof slab (`RoomParams::huts`): how thick it is and how far it overhangs the hut's faces, metres.
const HUT_ROOF_M: f32 = 0.18;
const HUT_EAVES_M: f32 = 0.12;
/// A hut's steel door (its size `ROOM_HUT_DOOR_M`): its frame's width, metres, the frame's and the painted leaf's
/// albedo, and its handle's (a lever 1.05 m up, 12 cm in from the leaf's latch edge).
const DOOR_FRAME_M: f32 = 0.05;
const DOOR_FRAME: Vec3f = vec3f(0.3, 0.31, 0.3);
const DOOR_LEAF: Vec3f = vec3f(0.17, 0.2, 0.19);
const DOOR_HANDLE: Vec3f = vec3f(0.45, 0.45, 0.43);
/// A hut's louvred vent: its width and height, its top under the hut's roof, the blades' pitch and the share of each
/// pitch a blade's lit face takes (the rest the dark inside under it), its frame's width, metres, and the galvanised
/// blades', the frame's and the dark inside's albedo.
const LOUVRE_M: [f32; 2] = [1.2, 0.8];
const LOUVRE_TOP_M: f32 = 0.35;
const LOUVRE_PITCH_M: f32 = 0.075;
const LOUVRE_BLADE_SHARE: f32 = 0.5;
const LOUVRE_FRAME_M: f32 = 0.04;
const LOUVRE_BLADE: Vec3f = vec3f(0.3, 0.31, 0.3);
const LOUVRE_FRAME: Vec3f = vec3f(0.36, 0.37, 0.36);
const LOUVRE_INSIDE: Vec3f = vec3f(0.025, 0.025, 0.025);
/// A plane's irradiance grid (`PlaneGrid`): its spacing as a share of the
/// nearest light's distance from the plane (measured on the studio presets
/// at 4096 against summing per texel: within 0.01 % on the mean and a few
/// percent at the worst texel, a dark one beside a light's cut), and the
/// most nodes one plane's grid takes: a light closer than that allows is
/// summed per lookup on the plane instead. 2^16 nodes is half a 512 wide
/// preview's texels, so a plane's grid never costs more than summing its
/// lights per texel over half that preview (the studio presets' largest
/// grid, a showroom's ceiling, takes about 38 000).
const GRID_SHARE: f32 = 0.08;
const GRID_NODES_MAX: usize = 1 << 16;
/// The nearest a light counts as standing to a plane, metres: no grid is
/// finer than GRID_SHARE of it.
const GRID_NEAR_M: f32 = 0.01;
/// The outside's light through an opening is measured over this many
/// cosine-weighted directions a side (`Opening::daylight`), and a disc in it
/// over this many points a side.
const DAYLIGHT_SIDE: usize = 24;

/// The width (radians) of the cell each of an opening's DAYLIGHT_SIDE² daylight looks stands for (the projected
/// hemisphere, pi, shared among them): what a point light one of them meets is spread over.
pub(crate) fn daylight_cell() -> f32 {
    (std::f32::consts::PI / (DAYLIGHT_SIDE * DAYLIGHT_SIDE) as f32).sqrt()
}
const DISC_SIDE: usize = 16;

/// The room's flat surfaces, the planes of its box (`Hit::plane`, the grids):
/// the floor, the ceiling, the walls at -x (west), +x (east), -z (north) and +z (south).
const FLOOR: usize = 0;
const CEILING: usize = 1;
const WEST: usize = 2;
const EAST: usize = 3;
const NORTH: usize = 4;
const SOUTH: usize = 5;

/// Where an arched room's open-end texel is looked at (`Room::radiance`), in texels from its middle, across and up: a
/// five by five grid of equal looks spread as a tent four texels wide is (each the middle of a fifth of the tent's
/// area: 2 (-1 + sqrt(2 p)) for p = 0.1, 0.3, 0.5), so the texel is the tent's mean round it. (Two texels wide was
/// too narrow once the lining was old, sooty brick: the sky 50 to 75 times the lining, a tent's outer texel at a
/// tenth of the sky already showed white, and the visible edge stepped a texel a row; birbeck_street_underpass's
/// mouth is graded over four or five texels.)
const OPEN_END_LOOKS: [f32; 5] = [-1.1056, -0.4508, 0.0, 0.4508, 1.1056];
/// How far from an arched room's open outline a texel's tent (`OPEN_END_LOOKS`) still reaches it, in footprints (its
/// two texels, and half a texel more for a diagonal's corner and the footprint's own stretch).
const OPEN_END_REACH: f32 = 2.5;
/// The seed of where a cast tunnel lining's clean band ends (`Room::side_surface`).
const LINING_SEED: u32 = 0x6c69_6e65;
/// An arched room's vault (`RoomParams::arch`), in place of the ceiling: the arc rolled out flat, its own
/// coordinates (z, s) along the room and round the arc from the west springing (`ArchSection::s_at`).
const VAULT: usize = 6;
/// An arched room's vault grid steps at most this share of the arc's radius (3 degrees of its turn), so a light's
/// irradiance follows the vault's normal turning between the nodes as well as its distance.
const VAULT_TURN_STEP: f32 = 0.05;

/// An arched room's ribs (`RoomArch::rib_bay_m`): lattice arches of steel angle, their outer chord's middle this far in
/// from the cladding (the purlins lie between), their chords' and their web's half widths in their plane, how far each
/// stands either side of it along the room, and the web's pitch per unit of depth (a post at every node). Up the walls
/// a rib is a lattice column RIB_LEG of its depth deep; across each springing it deepens into the vault's depth over a
/// haunch reaching RIB_KNEE of the depth down the wall and round the vault (the deep knee), its inner chord straight
/// across the corner.
const RIB_TOP: f32 = 0.22;
const RIB_CHORD: f32 = 0.05;
const RIB_WEB: f32 = 0.024;
const RIB_SLAB: f32 = 0.05;
const RIB_PITCH: f32 = 1.4;
const RIB_LEG: f32 = 0.3;
const RIB_KNEE: f32 = 2.2;
/// Lattice ties along the hall (`Steel::ties`), one under the crown and one along each eave, their depth a share of the
/// ribs' (a node at every rib), their eave ones' top this far under the springing; their members' half widths and
/// half thickness across the hall.
const TIE_DEPTH: f32 = 0.5;
const TIE_EAVE_DROP: f32 = 0.08;
const TIE_CHORD: f32 = 0.04;
const TIE_WEB: f32 = 0.02;
const TIE_SLAB: f32 = 0.04;
/// The eave ties as his: shallower and far denser than the crown's (their depth, a share of the ribs', and the length of
/// a panel, metres, about), of lighter angles (their members' half widths), painted as the purlins (`RoomArch::purlin_color`;
/// without purlins, the ribs' paint at EAVE_TIE_TONE): a dark lattice in front of the eave strip.
const EAVE_TIE_DEPTH: f32 = 0.3;
const EAVE_TIE_PANEL: f32 = 0.3;
const EAVE_TIE_CHORD: f32 = 0.03;
const EAVE_TIE_WEB: f32 = 0.012;
const EAVE_TIE_TONE: f32 = 0.45;
/// Fly braces (`Steel::braces`): from a rib's inner chord up to every other purlin, one each way along the hall, reaching
/// this share of the rib's depth along it; their radius, and the radius of the struts along the hall at their feet.
const FLY_REACH: f32 = 0.9;
const FLY_RADIUS: f32 = 0.022;
const STRUT_RADIUS: f32 = 0.035;
/// The walls' intermediate columns (`Steel::columns`), one in the middle of every bay: their half width and the shadow
/// each throws on the cladding beside it (its width, how dark).
const COLUMN_HALF: f32 = 0.08;
const COLUMN_SHADOW: (f32, f32) = (0.12, 0.35);
/// A door's head girder (`RoomArch::girder_m`): its plane this far in from the end wall, its half thickness along the
/// room, its chords' and web's half widths.
const GIRDER_IN: f32 = 0.6;
const GIRDER_SLAB: f32 = 0.12;
const GIRDER_CHORD: f32 = 0.09;
const GIRDER_WEB: f32 = 0.04;
/// A door's jamb columns (`Steel::jambs`): box columns this half wide each way, in the girder's plane, either side of
/// the opening. Its sliding leaves (`Steel::leaves`), corrugated, parked either side against the end wall: each its
/// plane's distance in from the end wall and how far it reaches into the opening past its jamb's edge, and the shade
/// of each in the stack (the leaves are sheets of the walls' cladding, a little apart in tone).
const JAMB_HALF: f32 = 0.18;
const LEAVES: [(f32, f32); 3] = [(0.12, 0.7), (0.24, 0.45), (0.36, 0.2)];
const LEAF_TONE: [f32; 3] = [0.82, 0.92, 0.86];
/// The purlins' half width round the vault and the shadow each throws on the cladding toward the springing (its
/// width and how dark), and the girts' spacing up the walls (`RoomArch::purlin_m`).
const PURLIN_HALF: f32 = 0.035;
const PURLIN_SHADOW: (f32, f32) = (0.09, 0.3);
const GIRT_STEP: f32 = 2.6;
/// A skylight's edge (where the sheet laps its frame: darker, m) and how far its panels' light is drawn out past the
/// vault (the strip lighting the room, `Room::skylight_rows`), so no point of the vault lies in front of it.
const SKYLIGHT_EDGE: f32 = 0.05;
const SKYLIGHT_LIFT: f32 = 0.02;
/// What a skylight's milky sheet (and the eave strip's) sends back of the light inside falling on it: by day nothing
/// beside the sky's light through it, by night all that shows of it, a dark sheet lit faintly from inside (a weathered
/// sheet, half the hangar's dirty cladding's albedo).
const SKYLIGHT_REFLECT: f32 = 0.05;
/// A high-bay's bell (`ray_to_bell`, round 5 M4), as his hangar_interior's measured at 4x and 8x (seen 30 to 50
/// degrees from below): a conical ochre cap, its sides about 36 degrees off the axis, from a collar round the stem down
/// to a pale skirt nearly as wide as the rim, and at the skirt's foot a rolled lip that turns its face down and out
/// (catching the floor's and the door's light: his lip 2.6 to 3.9 times the map's median, the skirt over it 1.3 to
/// 1.9, the cap's upper slope 4 to 5). The profile, from the mouth up, as (height over the box's height, radius over
/// the rim's): the lip from the mouth to BELL_PROFILE[1], the skirt to [2], the cone to [3], the collar to the top.
pub(crate) const BELL_PROFILE: [(f32, f32); 5] = [(0.0, 0.94), (0.06, 1.0), (0.35, 0.95), (0.93, 0.2), (1.0, 0.18)];
/// The paint of a bell's skirt and lip (linear RGB): his pale cream enamel, the lip the palest.
const BELL_SKIRT: [f32; 3] = [0.5, 0.48, 0.42];
const BELL_LIP: [f32; 3] = [0.72, 0.7, 0.64];
/// The looks along a ray a bell's profile is found by (`ray_to_bell`), and the halvings that place its edge.
const BELL_STEPS: usize = 24;
const BELL_REFINE: usize = 6;
/// How far a light's pool (`Room::pool_of`) stands off the surface it lies on, so the surface itself is not lit by it.
const POOL_LIFT: f32 = 0.01;
/// The ways a light's beam or its pool's light is followed round the room when the lights are put in
/// (`Room::lobe_share`): enough that a share is good to a percent or two, cast once per light in a cone.
const LOBE_WAYS: usize = 64;
/// An arched room with skylights has a translucent eave strip along both side walls' tops (`Room::eaved`): its height
/// under the springing, its glow as a share of the skylights' mean (it faces across, they face the sky), and the bright
/// dots along its top where the vault's sheets' troughs leave gaps (their spacing, the cladding's profile's, their half
/// size and how bright).
const EAVE_STRIP: f32 = 0.32;
const EAVE_GLOW: f32 = 0.55;
const EAVE_DOTS: (f32, f32, f32) = (0.2, 0.025, 2.5);
/// An arched room's slab (`Room::hangar_floor`): its marks' seed, and how far out from the middle its tyre streaks run
/// (a share of the half width: full to the first, gone by the second).
const HANGAR_TYRES: (f32, f32) = (0.57, 0.93);
const HANGAR_SEED: u32 = 0x4a96_e2d1;

/// An arched room's steel (`RoomArch::rib_bay_m`, `girder_m`): lattice trusses, each in a plane across the room or
/// along it, and fly braces, drawn over the room as its rigging is (each member covering its share of the texel, lit as
/// the room lights it, casting no shadow); and the walls' intermediate columns, drawn on the cladding.
#[derive(Debug)]
struct Steel {
    /// The ribs' truss round the section (`ArchSection::inside` and `round`), the planes (z) they stand in and their
    /// depth up the walls; across each springing their haunch (`Steel::rib_member`): the stretch round the section it
    /// takes (from the panel node at or under its foot to the one at or past its head, as `round` measures from the
    /// nearer wall's foot) and its members in the west one (each a segment in the section, across from the middle and
    /// up from the floor, and its half width); and the deepest in from the outline they reach (a haunch's inner chord
    /// across the corner, or the vault's).
    rib: Truss,
    ribs: Vec<f32>,
    leg: f32,
    zone: (f32, f32),
    haunch: Vec<(Vec2f, Vec2f, f32)>,
    reach: f32,
    /// The ties along the hall: each its plane (x, across from the middle), its top's height over the floor, its
    /// truss (along the hall from the north end, down from its top) and its paint.
    ties: Vec<(f32, f32, Truss, Vec3f)>,
    /// The fly braces (rods from a rib's inner chord up to a purlin) and the struts at their feet along the hall from the
    /// first rib to the last, and the planes (z) of the walls' columns.
    braces: Vec<Rod>,
    columns: Vec<f32>,
    /// A girder over each end wall's door: its plane (z), its top's height over the floor and its truss (along the end
    /// wall from its west corner, down from its top).
    girders: Vec<(f32, f32, Truss)>,
    /// Each such door's jamb columns (their plane z, their middle x, their top's height over the floor) and its leaves
    /// (their plane z, from x to x, their top's height over the floor, their place in the stack).
    jambs: Vec<(f32, f32, f32)>,
    leaves: Vec<(f32, f32, f32, f32, usize)>,
    albedo: Vec3f,
}

impl Steel {
    /// The height over the floor of a rib's inner chord's underside over the point `x` across from the middle and `z`
    /// along the hall, where a rib stands there (within its thickness along the room) over the vault past its haunches;
    /// None elsewhere. A high-bay's drop pipe hangs from it (`Room::wires_of`). The preset puts its high-bays on ribs
    /// (presets.rs hangar(), HIGH_BAY_DROP_M): a bell off a rib by more than RIB_SLAB along the hall keeps
    /// the pipe up to the vault, and one whose top stands over the chord's underside gets no stem at all.
    fn rib_over(&self, arch: &ArchSection, x: f32, z: f32) -> Option<f32> {
        if !self.ribs.iter().any(|rib| (z - rib).abs() <= RIB_SLAB) {
            return None;
        }
        let radius = arch.radius - (self.rib.top + self.rib.depth + self.rib.chord);
        if !(x.abs() < radius) {
            return None;
        }
        let y = arch.centre + (radius * radius - x * x).sqrt();
        let along = arch.round(vec2f(x, y)).0;
        (along > self.zone.1 && along < arch.round_length() - self.zone.1).then_some(y)
    }

    /// The member of a rib nearest `p` in its plane (the section: across from the middle, up from the floor; `inside`
    /// its depth in from the outline, `ArchSection::inside`, `along` its place round it, `ArchSection::round`, `round`
    /// the whole way round). Up a wall the truss is the leg's depth, over the vault its full depth (`Truss::nearest_at`);
    /// across a springing its haunch's members: the outer chord round the outline's corner, the inner chord straight
    /// from the leg's to the vault's, and the web between them, each a segment found by its distance. The haunch is
    /// one piece across the corner, where `inside` and `round` turn from the wall to the vault.
    fn rib_member(&self, p: Vec2f, inside: (f32, Vec2f), along: (f32, Vec2f), round: f32) -> Member {
        let a = along.0.min(round - along.0);
        if !(a > self.zone.0 && a < self.zone.1) {
            let deep = if a <= self.zone.0 { self.leg } else { self.rib.depth };
            return self.rib.nearest_at(inside, along, true, deep);
        }
        // (in the west haunch: the east one is its mirror)
        let q = vec2f(-p.x.abs(), p.y);
        let mut best = Member { gap: inside.0 - self.rib.top, normal: inside.1, half: self.rib.chord };
        for &(s0, s1, half) in &self.haunch {
            let m = segment_member(q, s0, s1, half);
            if m.gap.abs() - m.half < best.gap.abs() - best.half {
                best = m;
            }
        }
        if p.x > 0.0 {
            best.normal.x = -best.normal.x;
        }
        best
    }
}

/// A member along the segment from `a` to `b` (half `half` wide) as a point `q` in its plane sees it (`Member`): its
/// distance from the segment, across it (signed) or past an end, and the way that grows.
fn segment_member(q: Vec2f, a: Vec2f, b: Vec2f, half: f32) -> Member {
    let ab = b - a;
    let l2 = ab.x * ab.x + ab.y * ab.y;
    let s = if l2 > 1.0e-12 { (((q.x - a.x) * ab.x + (q.y - a.y) * ab.y) / l2).clamp(0.0, 1.0) } else { 0.0 };
    let off = q - (a + ab * s);
    let len = off.length();
    if s > 0.0 && s < 1.0 {
        let l = l2.sqrt();
        let n = vec2f(-ab.y / l, ab.x / l);
        Member { gap: off.x * n.x + off.y * n.y, normal: n, half }
    } else if len > 1.0e-9 {
        Member { gap: len, normal: off / len, half }
    } else {
        Member { gap: 0.0, normal: vec2f(-ab.y, ab.x) / l2.sqrt().max(1.0e-9), half }
    }
}

/// An arched room's skylights (`RoomArch::skylights`): two rows of panels in the vault, one each side of the crown.
#[derive(Debug)]
struct Skylights {
    /// Each row's middle round the vault (its s) and a panel's half sizes along the room and round the vault.
    rows: [f32; 2],
    half: Vec2f,
    /// The bays (`RoomArch::rib_bay_m`): their length, where the first starts, how many; a row has a panel in every
    /// other bay, the west row from the first, the east one from the second.
    bay: f32,
    start: f32,
    bays: usize,
    tint: Vec3f,
    glass: f32,
    /// Each row's panels' radiance into the room (`with_skylight_light`): the sky's and the discs' light on it,
    /// spread by the milky glass.
    glow: [Vec3f; 2],
}

impl Skylights {
    /// How many panels row `r` holds.
    fn panels(&self, r: usize) -> usize {
        (self.bays + 1 - r) / 2
    }
}

/// What holds one light in the room (`Room::with_lights`): where the light
/// stands, metres, and its half height. A light placed by its direction
/// hangs when it reaches near the ceiling or starts high; a face placed in
/// metres (`by_bottom`) hangs only when its bottom is high, so a face
/// turned until a corner nears the ceiling still stands on its tripod.
#[derive(Clone, Copy, Debug)]
pub struct Stand {
    pub at: Vec3f,
    pub half_height: f32,
    pub by_bottom: bool,
    /// The light's model draws its own stand (light_model_stand.rs) where it stands on the floor
    /// (`Room::stands_on_floor`): the room then draws no pole and legs for it.
    pub modelled: bool,
}

/// One light in the room.
#[derive(Clone, Debug)]
pub struct RoomLight {
    /// Where it stands (map frame, metres from the camera) and the way it shines.
    pub pos: Vec3f,
    pub normal: Vec3f,
    /// Its radiant intensity along its normal, per channel.
    pub intensity: Vec3f,
    /// Its area over pi: the near-field term of its form factor.
    pub near: f32,
    /// Its entry in the studio's list, for its beam (`LightFx::beam`).
    pub entry: usize,
    /// Whether its grid, doors or gobo shape its beam (else it is a bare Lambertian face).
    pub shaped_beam: bool,
    /// It shines all round (a candle's flame): `intensity` is its intensity
    /// every way and `normal` is not read.
    pub omni: bool,
    /// Its own beam's exponent k (`LightFx::cone`): its face throws cos^k of its light off its axis, so it puts out
    /// 2 / (k + 2) of a Lambertian face's light, laid where its axis meets the room as a pool (`Room::with_lights`).
    /// 0 for a face that throws its light as a Lambertian face does.
    pub cone: f32,
}

impl RoomLight {
    /// Whether a point at `x` lies in front of it (always, for one that shines all round).
    fn fronts(&self, x: Vec3f) -> bool {
        self.omni || self.normal.dot(x - self.pos) > 0.0
    }
}

/// A thin cylinder from `a` to `b`, of `albedo`.
#[derive(Clone, Copy, Debug)]
struct Rod {
    a: Vec3f,
    b: Vec3f,
    radius: f32,
    albedo: f32,
    /// The cone round the camera that holds the rod and its faded edge:
    /// its axis and the cosine of its half angle (-1 when the camera is
    /// inside the rod's bounding sphere). A view ray outside it misses the rod.
    axis: Vec3f,
    cos_reach: f32,
}

impl Rod {
    fn new(a: Vec3f, b: Vec3f, radius: f32) -> Rod {
        let (axis, cos_reach) = reach_cone((a + b) * 0.5, 0.5 * (b - a).length() + radius);
        Rod { a, b, radius, albedo: METAL_ALBEDO, axis, cos_reach }
    }
}

/// A parking deck's service pipes under its slab (`Room::services`): each side of its middle aisle, beside the
/// nearest rib, a grey drain main and a red sprinkler main along the deck, side by side on galvanised trapeze brackets
/// (a strut across under both, hung on two rods, a clamp round each pipe), the sprinkler's branches across the deck
/// out to that side's wall on their own hangers (a clamp round the branch at each), and the sprinkler heads under the
/// branches. Each pipe and each row of hangers is found along its run (one closest approach per run, the nearest of a
/// row's rods or struts by its spacing), not rod by rod, and of the branches only those the ray passes near; they are
/// lit as the room lights them and cast no shadow. Since round 4 they hang under the battens' faces (the owner: pipes
/// that read, brackets that catch the light): the fittings' light falls on their tops and the struts, as on a real
/// deck's, and they are seen in the puddles' mirror.
#[derive(Debug)]
struct Services {
    /// The box holding them all (least corner, greatest).
    lo: Vec3f,
    hi: Vec3f,
    /// The mains, and the rows of rods their brackets hang from (one at each end of the struts).
    mains: Vec<Run>,
    rods: Vec<Ticks>,
    /// The brackets' struts under the mains, one row a side (all at the same places along z).
    struts: Vec<Struts>,
    /// The branches, one a bay, each with its hangers and its heads.
    branches: Vec<(Run, Ticks, Ticks)>,
}

/// The trapeze brackets' struts (`Services`): level bars along x from `from` to `to` at `y`, one at `start` along z
/// and every `step` on, `count` of them, of `radius` (a 41 mm channel seen as a rod).
#[derive(Clone, Copy, Debug)]
struct Struts {
    from: f32,
    to: f32,
    y: f32,
    start: f32,
    step: f32,
    count: usize,
    radius: f32,
}

/// A level pipe running along z (or x) from `from` to `to`, its axis at `across` (x, or z) and `y`, of `radius` and
/// `albedo`.
#[derive(Clone, Copy, Debug)]
struct Run {
    along_z: bool,
    across: f32,
    y: f32,
    from: f32,
    to: f32,
    radius: f32,
    albedo: Vec3f,
}

/// Upright rods (hangers, sprinkler heads) along a line running along z (or x) at `across`: one at `start` and every
/// `step` on, the k-th from `y0` up to `tops[k]`, of `radius` and `albedo`.
#[derive(Clone, Debug)]
struct Ticks {
    along_z: bool,
    across: f32,
    start: f32,
    step: f32,
    y0: f32,
    tops: Vec<f32>,
    radius: f32,
    albedo: Vec3f,
}

/// The service pipes (`Services`): the drain main's and the sprinkler main's radius (a 125 mm and an 80 mm pipe), the
/// branches' (50 mm), the hangers' (threaded rod) and the heads' (a pendant head 7 cm long), metres; the gap left
/// under a beam's soffit and between the pipes and what they pass; the hangers' spacing along a main and along a
/// branch; and their albedos (grey PVC, red paint, galvanised steel, brass).
const DRAIN_RADIUS: f32 = 0.0625;
const SPRINKLER_RADIUS: f32 = 0.04;
const BRANCH_RADIUS: f32 = 0.025;
const HANGER_RADIUS: f32 = 0.006;
const HEAD_RADIUS: f32 = 0.012;
const HEAD_LENGTH: f32 = 0.07;
const SERVICE_GAP: f32 = 0.03;
const HANGER_STEP: f32 = 4.0;
const BRANCH_HANGER_STEP: f32 = 3.0;
const DRAIN_ALBEDO: Vec3f = vec3f(0.48, 0.48, 0.47);
const SPRINKLER_ALBEDO: Vec3f = vec3f(0.6, 0.07, 0.04);
const HANGER_ALBEDO: f32 = 0.3;
const HEAD_ALBEDO: Vec3f = vec3f(0.45, 0.33, 0.14);
/// The trapeze brackets (round 4): how far under the beams' soffit their struts hang (the mains then lie under the
/// battens' faces), the strut's radius (a 41 mm channel), how far it reaches past the pipes, the clamps round the pipes
/// (as much again round them, half as long along them), and galvanised steel's albedo (the struts, the clamps).
const TRAPEZE_DROP: f32 = 0.45;
/// How far east of the deck's middle aisle line its east pair of mains starts looking for a clear slot (round 4b): over
/// the driving aisle the eye stands in, beside its lane, where a look along the aisle finds them overhead.
const AISLE_SERVICES: f32 = 1.6;
const BRACKET_STRUT_RADIUS: f32 = 0.0205;
const STRUT_REACH: f32 = 0.07;
const CLAMP_THICK: f32 = 0.006;
const CLAMP_HALF: f32 = 0.02;
const GALVANISED_ALBEDO: f32 = 0.55;

/// The closest approach of the camera's ray along `d` (unit) to the level line running along z (or x) at `across`
/// and `y`: the ray's distance there, the gap, where along the line it lies, and the normal of a pipe of `radius`
/// round the line where the ray meets it (or grazes it). None behind the camera or for a ray along the line.
fn ray_to_run(d: Vec3f, along_z: bool, across: f32, y: f32, radius: f32) -> Option<(f32, f32, f32, Vec3f)> {
    let (dc, da) = if along_z { (d.x, d.z) } else { (d.z, d.x) };
    let denom = dc * dc + d.y * d.y;
    if !(denom > 1.0e-10) {
        return None;
    }
    let t = (dc * across + d.y * y) / denom;
    if !(t > 0.0) {
        return None;
    }
    let (qc, qy) = (dc * t - across, d.y * t - y);
    let gap = (qc * qc + qy * qy).sqrt();
    // (on the pipe's face toward the camera: out from the axis toward the ray, turned back along it as far as the ray
    // passes inside)
    let s = (gap / radius).min(1.0);
    let back = (1.0 - s * s).sqrt() / denom.sqrt();
    let (ec, ey) = if gap > 1.0e-9 { (qc / gap, qy / gap) } else { (0.0, 0.0) };
    let (nc, ny) = (ec * s - dc * back, ey * s - d.y * back);
    let normal = if along_z { vec3f(nc, ny, 0.0) } else { vec3f(0.0, ny, nc) };
    Some((t, gap, da * t, normal))
}

/// The cone round the camera that holds a sphere of radius `reach` round
/// `centre` and a faded edge past it: its axis and the cosine of its half
/// angle (-1 when the camera is inside the sphere).
fn reach_cone(centre: Vec3f, reach: f32) -> (Vec3f, f32) {
    let far = centre.length();
    if far > reach * 1.001 {
        let angle = (reach / far).asin() + LINE_FOOT;
        (centre / far, if angle < std::f32::consts::PI { angle.cos() } else { -1.0 })
    } else {
        (vec3f(0.0, 1.0, 0.0), -1.0)
    }
}

/// A light fitting's body (pattern.rs `housings`): a box round `centre`
/// (map frame, metres from the camera), `half` its half extents along its
/// `axes` (unit, at right angles; the third the light's front), of
/// `albedo` (linear RGB: a grey, or a painted bell's colour), lit as the room is; its front face, under the light's own
/// face, of grey `face`. A `dome` (a round high-bay's, pattern.rs `domed`) is the bell inside that box over its
/// front face, as wide as the box and as high as it is deep, open on its front face (its light's), not the box.
#[derive(Clone, Copy, Debug)]
pub struct Housing {
    pub centre: Vec3f,
    pub axes: [Vec3f; 3],
    pub half: Vec3f,
    pub albedo: Vec3f,
    pub face: f32,
    pub dome: bool,
}

/// The radius (over the rim's) of a bell's profile (`BELL_PROFILE`) at `z` (over the box's height) up from its mouth,
/// and its slope there (radius over height, both in those units); None past its ends.
fn bell_radius(z: f32) -> Option<(f32, f32)> {
    if !(z >= 0.0 && z <= 1.0) {
        return None;
    }
    let k = BELL_PROFILE.windows(2).position(|w| z <= w[1].0).unwrap_or(BELL_PROFILE.len() - 2);
    let ((z0, r0), (z1, r1)) = (BELL_PROFILE[k], BELL_PROFILE[k + 1]);
    let slope = (r1 - r0) / (z1 - z0).max(1.0e-6);
    Some((r0 + slope * (z - z0), slope))
}

/// What part of a bell (`BELL_PROFILE`) a point `z` (over the box's height) up from the mouth lies on: its paint, the
/// lip's or the skirt's, or None on the cap (the housing's own colour).
fn bell_paint(z: f32) -> Option<Vec3f> {
    if z < BELL_PROFILE[1].0 {
        Some(vec3f(BELL_LIP[0], BELL_LIP[1], BELL_LIP[2]))
    } else if z < BELL_PROFILE[2].0 {
        Some(vec3f(BELL_SKIRT[0], BELL_SKIRT[1], BELL_SKIRT[2]))
    } else {
        None
    }
}

/// A dome (`Housing::dome`) as a high-bay's enamelled bell, as his hangar_interior's: the surface of revolution of
/// `BELL_PROFILE` round the box's axis, its rim the box's half width, its top the box's back, open at its mouth (the
/// light's face). As `ray_to_box`: the least over the ray of how far outside it its point lies (metres: past its radius
/// at that height, or past its top or its mouth; negative inside, also for a ray in through the mouth), and where it
/// enters (its side or its open mouth) its distance and normal there. The ray is looked along at BELL_STEPS points over
/// the box's span and its entry placed by BELL_REFINE halvings: only looks near a bell come here (`Room` culls them by
/// each body's cone).
fn ray_to_bell(d: Vec3f, h: &Housing) -> Option<(f32, f32, Vec3f)> {
    let (a, depth) = (h.half.x.min(h.half.y).max(1.0e-6), (2.0 * h.half.z).max(1.0e-6));
    // (the bell's frame: its mouth's middle, z up the axis into the bell)
    let mouth = h.centre + h.axes[2] * h.half.z;
    let up = -h.axes[2];
    let (o, v) = (-mouth, d);
    let at = |t: f32| {
        let p = o + v * t;
        let z = p.dot(up);
        let radial = p - up * z;
        (radial.length(), z, radial)
    };
    // how far outside the bell a point lies, metres: past the profile's radius, or above its top, or under its mouth
    let excess = |t: f32| {
        let (rho, z, _) = at(t);
        let zs = z / depth;
        let side = match bell_radius(zs.max(0.0).min(1.0)) {
            Some((r, _)) => rho - r * a,
            None => rho - a,
        };
        side.max(z - depth).max(-z)
    };
    // the span of the ray within the sphere round the box (`reach` round its middle), looked along evenly; a ray
    // passing outside it (it never enters the bell) is looked along within twice that, for how near it passes
    let mid = h.centre;
    let (tc, reach) = (mid.dot(v), (a * a + 0.25 * depth * depth).sqrt() * 1.05);
    let off2 = (mid - v * tc).length_squared();
    let within = |radius: f32| (off2 < radius * radius).then(|| (radius * radius - off2).max(0.0).sqrt());
    let Some(half_span) = within(reach).or_else(|| within(2.0 * reach)) else {
        return None;
    };
    let (t0, t1) = ((tc - half_span).max(0.0), tc + half_span);
    if !(t1 > t0) {
        return None;
    }
    let dt = (t1 - t0) / BELL_STEPS as f32;
    let (mut least, mut entry) = (f32::INFINITY, None);
    let mut prev = (t0, excess(t0));
    least = least.min(prev.1);
    for i in 1..=BELL_STEPS {
        let t = t0 + dt * i as f32;
        let e = excess(t);
        least = least.min(e);
        if entry.is_none() && prev.1 > 0.0 && e <= 0.0 {
            entry = Some((prev.0, t));
        }
        prev = (t, e);
    }
    let Some((mut lo, mut hi)) = entry else {
        return if least.is_finite() && least < reach {
            // passing by: where it comes nearest, as a box's silhouette is (no light is laid where the excess is over 0)
            let tn = (t0..=t1).contains(&tc).then_some(tc).unwrap_or(0.5 * (t0 + t1));
            let (_, _, radial) = at(tn);
            Some((least.max(0.0), tn, radial.normalize()))
        } else {
            None
        };
    };
    for _ in 0..BELL_REFINE {
        let m = 0.5 * (lo + hi);
        if excess(m) > 0.0 {
            lo = m;
        } else {
            hi = m;
        }
    }
    let t = hi;
    let (_, z, radial) = at(t);
    // (in through the open mouth, where the step before it lay under the mouth inside its rim: the face's normal; else
    // the side's, outward and tilted by its slope)
    let (rho_lo, z_lo, _) = at(lo);
    let rim = bell_radius((z_lo / depth).max(0.0).min(1.0)).map_or(1.0, |(r, _)| r) * a;
    if -z_lo >= rho_lo - rim {
        return Some((least, t, h.axes[2]));
    }
    let slope = bell_radius((z / depth).min(1.0)).map_or(0.0, |(_, s)| s) * a / depth;
    let n = (radial.normalize() - up * slope).normalize();
    Some((least, t, n))
}

/// What a bell's (`Housing::dome`) enamel inside, of albedo `h.face`, sends back of the light through its mouth, as the
/// albedo of a flat face across the mouth: the inside sees out only through its mouth, the share F of its view the
/// mouth's area over the inside's (the profile's, `BELL_PROFILE`: its sides and the collar's top), and the rest is
/// itself, so its radiosity is albedo F E / (1 - albedo (1 - F)) of the irradiance E through the mouth, never the whole
/// albedo a flat face across it would send back.
fn bell_inside(h: &Housing) -> f32 {
    let (a, depth) = (h.half.x.min(h.half.y).max(1.0e-6), (2.0 * h.half.z).max(1.0e-6));
    let mut inside = 0.0;
    for w in BELL_PROFILE.windows(2) {
        let ((z0, r0), (z1, r1)) = (w[0], w[1]);
        let slant = ((r1 - r0) * a).hypot((z1 - z0) * depth);
        inside += std::f32::consts::PI * (r0 + r1) * a * slant;
    }
    let top = BELL_PROFILE[BELL_PROFILE.len() - 1].1 * a;
    inside += std::f32::consts::PI * top * top;
    let lip = BELL_PROFILE[0].1 * a;
    let (albedo, f) = (h.face, (std::f32::consts::PI * lip * lip / inside).min(1.0));
    albedo * f / (1.0 - albedo * (1.0 - f))
}

/// Where a view ray from the camera along `d` passes box `h`: the least,
/// over the ray in front of the camera, of how far its point lies outside
/// the box along the axis it is farthest out on (metres, negative inside),
/// and where the ray enters the box grown by that much (or by nothing, where
/// it passes through): its distance and the face's outward normal. The
/// excess along the ray is the greatest of six lines in the distance (the
/// slabs' sides), so its least lies where two of them cross (or at the
/// camera). None where it enters nowhere in front of the camera.
fn ray_to_box(d: Vec3f, h: &Housing) -> Option<(f32, f32, Vec3f)> {
    if h.dome {
        return ray_to_bell(d, h);
    }
    let o = [-h.centre.dot(h.axes[0]), -h.centre.dot(h.axes[1]), -h.centre.dot(h.axes[2])];
    let v = [d.dot(h.axes[0]), d.dot(h.axes[1]), d.dot(h.axes[2])];
    let half = [h.half.x, h.half.y, h.half.z];
    let excess = |t: f32| (0..3).map(|i| (o[i] + t * v[i]).abs() - half[i]).fold(f32::MIN, f32::max);
    // The six lines: slope s v_i, offset s o_i - half_i.
    let lines: [(f32, f32); 6] = std::array::from_fn(|k| {
        let (i, s) = (k / 2, if k % 2 == 0 { 1.0 } else { -1.0 });
        (s * v[i], s * o[i] - half[i])
    });
    let mut least = excess(0.0);
    for a in 0..6 {
        for b in a + 1..6 {
            let slope = lines[a].0 - lines[b].0;
            if slope.abs() < 1.0e-9 {
                continue;
            }
            let t = (lines[b].1 - lines[a].1) / slope;
            if t > 0.0 {
                least = least.min(excess(t));
            }
        }
    }
    // Where the ray enters the box grown by the excess: the latest of its slabs' near sides.
    let grow = least.max(0.0) + 1.0e-6;
    let (mut t_in, mut t_out, mut normal) = (0.0f32, f32::INFINITY, Vec3f::default());
    for i in 0..3 {
        let hg = half[i] + grow;
        if v[i].abs() < 1.0e-9 {
            if o[i].abs() > hg {
                return None;
            }
            continue;
        }
        let (t1, t2) = ((-hg - o[i]) / v[i], (hg - o[i]) / v[i]);
        let (near, far) = (t1.min(t2), t1.max(t2));
        if near > t_in {
            t_in = near;
            normal = h.axes[i] * if v[i] > 0.0 { -1.0 } else { 1.0 };
        }
        t_out = t_out.min(far);
    }
    (t_in > 0.0 && t_in <= t_out).then_some((least, t_in, normal))
}

/// How far straight up from `o` box `h` begins (0 where `o` is in it), or
/// None where the line up misses it: its slabs' sides along the line.
fn rise_to_box(o: Vec3f, h: &Housing) -> Option<f32> {
    let half = [h.half.x, h.half.y, h.half.z];
    let (mut t_in, mut t_out) = (0.0f32, f32::INFINITY);
    for i in 0..3 {
        let (at, v) = ((o - h.centre).dot(h.axes[i]), h.axes[i].y);
        if v.abs() < 1.0e-9 {
            if at.abs() > half[i] {
                return None;
            }
            continue;
        }
        let (t1, t2) = ((-half[i] - at) / v, (half[i] - at) / v);
        t_in = t_in.max(t1.min(t2));
        t_out = t_out.min(t1.max(t2));
    }
    (t_in <= t_out).then_some(t_in)
}

/// How far, per metre along a view ray, a point of it can lie outside a
/// housing's box in the group's frame and still be drawn over it: the edge
/// fade (half LINE_FOOT) grown by sqrt 3 for the box's own axes against the
/// frame's, rounded up so that the float error of `ray_to_box` stays inside;
/// and the same in metres at the camera.
const HOUSING_NEAR_SLOPE: f32 = LINE_FOOT;
const HOUSING_NEAR_M: f32 = 1.0e-3;

/// One light's housings (`Room::with_housings`), with a grid over its face
/// that finds the few a view ray comes near: a lookup tests only those, in
/// the light's own order, so a pattern of many tubes costs about what one
/// of its cells does.
#[derive(Debug)]
struct HousingGroup {
    /// Each housing with the cone round the camera that holds it (`reach_cone`) and the two wires it hangs from,
    /// if it hangs (each with its own cone).
    housings: Vec<(Housing, Vec3f, f32, Option<[Rod; 2]>)>,
    /// The cone round the camera that holds them all (and so each one's).
    axis: Vec3f,
    cos_reach: f32,
    /// The grid's frame: two axes along the face, then the face's normal
    /// (the first housing's axes), and the box holding every housing in it,
    /// metres from the camera.
    frame: [Vec3f; 3],
    lo: [f32; 3],
    hi: [f32; 3],
    /// Cells along the frame's first two axes, and each cell's size, metres.
    cells: [usize; 2],
    cell: [f32; 2],
    /// Per cell (along the first axis, then rows up the second), the
    /// housings whose box in the frame overlaps it, in order: cell k's are
    /// `members[starts[k]..starts[k + 1]]`.
    starts: Vec<u32>,
    members: Vec<u32>,
}

thread_local! {
    /// A lookup's housings from more than one cell, sorted (`HousingGroup::near`).
    static HOUSINGS_NEAR: std::cell::RefCell<Vec<u32>> = const { std::cell::RefCell::new(Vec::new()) };
    /// A lookup's bodies, wires and service pipes over the room: (distance, cover, normal, albedo) (`Room::over_rigging`).
    static RIGGING_HITS: std::cell::RefCell<Vec<(f32, f32, Vec3f, Vec3f)>> = const { std::cell::RefCell::new(Vec::new()) };
}

impl HousingGroup {
    /// About one cell per housing, square on the face. Per build, each
    /// housing's eight corners and the cells its box overlaps, its wires'
    /// ends included (so a lookup finds a wire through its housing's cells).
    fn new(housings: Vec<(Housing, Option<[Rod; 2]>)>) -> Option<HousingGroup> {
        let first = housings.first()?.0;
        let frame = first.axes;
        // Each housing's box in the frame, from its half extents along its own axes, grown over its wires.
        let boxes: Vec<([f32; 3], [f32; 3])> = housings
            .iter()
            .map(|(h, wires)| {
                let (mut lo, mut hi) = ([0.0f32; 3], [0.0f32; 3]);
                for i in 0..3 {
                    let c = h.centre.dot(frame[i]);
                    let reach = (0..3).map(|k| h.axes[k].dot(frame[i]).abs() * [h.half.x, h.half.y, h.half.z][k]).sum::<f32>();
                    (lo[i], hi[i]) = (c - reach, c + reach);
                    for wire in wires.iter().flatten() {
                        for end in [wire.a, wire.b] {
                            let at = end.dot(frame[i]);
                            (lo[i], hi[i]) = (lo[i].min(at - wire.radius), hi[i].max(at + wire.radius));
                        }
                    }
                }
                (lo, hi)
            })
            .collect();
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for (l, h) in &boxes {
            for i in 0..3 {
                lo[i] = lo[i].min(l[i]);
                hi[i] = hi[i].max(h[i]);
            }
        }
        let n = housings.len();
        let (w, h) = ((hi[0] - lo[0]).max(1.0e-6), (hi[1] - lo[1]).max(1.0e-6));
        let across = ((n as f32 * w / h).sqrt().round() as usize).clamp(1, n);
        let cells = [across, n.div_ceil(across).clamp(1, n)];
        let cell = [w / cells[0] as f32, h / cells[1] as f32];
        let span = |b: &([f32; 3], [f32; 3]), i: usize| {
            let at = |x: f32| (((x - lo[i]) / cell[i]).floor().max(0.0) as usize).min(cells[i] - 1);
            at(b.0[i])..=at(b.1[i])
        };
        // Count each cell's housings, then lay them in, in order.
        let mut starts = vec![0u32; cells[0] * cells[1] + 1];
        for b in &boxes {
            for y in span(b, 1) {
                for x in span(b, 0) {
                    starts[y * cells[0] + x + 1] += 1;
                }
            }
        }
        for k in 1..starts.len() {
            starts[k] += starts[k - 1];
        }
        let mut fill = starts.clone();
        let mut members = vec![0u32; *starts.last().unwrap() as usize];
        for (j, b) in boxes.iter().enumerate() {
            for y in span(b, 1) {
                for x in span(b, 0) {
                    let k = y * cells[0] + x;
                    members[fill[k] as usize] = j as u32;
                    fill[k] += 1;
                }
            }
        }
        // The group's cone: round the sphere holding its box.
        let centre = (0..3).fold(Vec3f::default(), |s, i| s + frame[i] * (0.5 * (lo[i] + hi[i])));
        let radius = (0..3).map(|i| (0.5 * (hi[i] - lo[i])).powi(2)).sum::<f32>().sqrt();
        let (axis, cos_reach) = reach_cone(centre, radius);
        let housings = housings
            .into_iter()
            .map(|(h, wires)| {
                let (axis, cos_reach) = reach_cone(h.centre, h.half.length());
                (h, axis, cos_reach, wires)
            })
            .collect();
        Some(HousingGroup { housings, axis, cos_reach, frame, lo, hi, cells, cell, starts, members })
    }

    /// Calls `each` on every housing a view ray along `d` from the camera,
    /// before `t_room`, can be drawn over by (`ray_to_box` within the edge
    /// fade, where the ray enters it), in order; it may call it on a few
    /// more. Those it leaves out add nothing. Per lookup: the group's cone,
    /// the stretch of the ray within its box grown by the fade (six slab
    /// sides), the cells under that stretch and their housings, sorted when
    /// more than one cell holds them.
    fn near(&self, d: Vec3f, t_room: f32, mut each: impl FnMut(&(Housing, Vec3f, f32, Option<[Rod; 2]>))) {
        if d.dot(self.axis) < self.cos_reach {
            return;
        }
        // Where along the ray its point lies within the box grown by HOUSING_NEAR_M plus HOUSING_NEAR_SLOPE t.
        let v = [d.dot(self.frame[0]), d.dot(self.frame[1]), d.dot(self.frame[2])];
        let (mut t0, mut t1) = (0.0f32, t_room);
        let mut clip = |slope: f32, from: f32| {
            // slope t >= from
            if slope > 0.0 {
                t0 = t0.max(from / slope);
            } else if slope < 0.0 {
                t1 = t1.min(from / slope);
            } else if from > 0.0 {
                t1 = -1.0;
            }
        };
        for i in 0..3 {
            clip(v[i] + HOUSING_NEAR_SLOPE, self.lo[i] - HOUSING_NEAR_M);
            clip(HOUSING_NEAR_SLOPE - v[i], -self.hi[i] - HOUSING_NEAR_M);
        }
        if !(t0 <= t1) {
            return;
        }
        // The cells under that stretch, grown by its reach at its far end.
        let grow = HOUSING_NEAR_M + HOUSING_NEAR_SLOPE * t1;
        let mut range = [0..=0, 0..=0];
        for i in 0..2 {
            let (a, b) = (t0 * v[i], t1 * v[i]);
            let at = |x: f32| (((x - self.lo[i]) / self.cell[i]).floor().max(0.0) as usize).min(self.cells[i] - 1);
            range[i] = if t1.is_finite() { at(a.min(b) - grow)..=at(a.max(b) + grow) } else { 0..=self.cells[i] - 1 };
        }
        let cell = |x: usize, y: usize| {
            let k = y * self.cells[0] + x;
            &self.members[self.starts[k] as usize..self.starts[k + 1] as usize]
        };
        let ([x0, x1], [y0, y1]) = ([*range[0].start(), *range[0].end()], [*range[1].start(), *range[1].end()]);
        if x0 == x1 && y0 == y1 {
            for &j in cell(x0, y0) {
                each(&self.housings[j as usize]);
            }
            return;
        }
        let mut near = HOUSINGS_NEAR.with(|n| std::mem::take(&mut *n.borrow_mut()));
        near.clear();
        for y in y0..=y1 {
            for x in x0..=x1 {
                near.extend_from_slice(cell(x, y));
            }
        }
        near.sort_unstable();
        near.dedup();
        for &j in &near {
            each(&self.housings[j as usize]);
        }
        HOUSINGS_NEAR.with(|n| *n.borrow_mut() = near);
    }
}

/// Where the floor's mirror looks one light up (`Mirror`): the place in the
/// room its light stands on, which the mirrored ray meets.
#[derive(Clone, Copy, Debug)]
pub enum MirrorProxy {
    /// The plane `p . normal = offset` (metres): a light's face.
    Plane { normal: Vec3f, offset: f32 },
    /// The sphere round the camera this far off, metres: a stroke's pieces,
    /// or a light that stands nowhere of its own.
    Sphere { radius: f32 },
}

impl MirrorProxy {
    /// How far along the mirrored ray `r` from `o` it meets this place: a
    /// sphere's no further than `reach`, where the room stops it. None when
    /// the ray runs away from it (a floor point beyond that light).
    fn meet(&self, o: Vec3f, r: Vec3f, reach: f32) -> Option<f32> {
        match *self {
            MirrorProxy::Plane { normal, offset } => {
                let t = (offset - o.dot(normal)) / r.dot(normal);
                (t > 0.0 && t < f32::INFINITY).then_some(t)
            }
            MirrorProxy::Sphere { radius } => {
                // |o + r t| = radius: the near root from outside it, the far one from within.
                let b = o.dot(r);
                let c = o.dot(o) - radius * radius;
                let disc = b * b - c;
                if !(disc > 0.0) {
                    return None;
                }
                let (near, far) = (-b - disc.sqrt(), -b + disc.sqrt());
                let t = if near > 0.0 {
                    near
                } else if far > 0.0 {
                    far
                } else {
                    return None;
                };
                Some(t.min(reach))
            }
        }
    }
}

/// The half-angle, radians, of a floor of `roughness`'s lobe where the
/// mirrored ray lands `t` along from the floor, `len` from the camera, as
/// the camera sees it: about roughness squared, spread over the path.
fn mirror_lobe(roughness: f32, t: f32, len: f32) -> f32 {
    (1.4 * roughness * roughness * t / len.max(1.0e-4)).min(1.2)
}

/// The floor's lobe round a mirrored ray as its mirror of the outside and of
/// the open walls takes it (`Room::outside_mirrored`): half-angles `a`
/// across (horizontal) and `b` up, about 1.4 roughness^2 radians, the
/// upward one drawn out toward the camera the flatter the floor is seen,
/// neither narrower than half the map's texel.
struct Lobe {
    r: Vec3f,
    a: f32,
    b: f32,
    across: Vec3f,
    up: Vec3f,
}

/// Where a lobe meets an open wall's plane (`Lobe::on`): the middle of its
/// footprint and the footprint's half sizes, in the opening's own axes,
/// metres, and the opening's half sizes.
struct OnMouth {
    half: Vec2f,
    u: f32,
    v: f32,
    du: f32,
    dv: f32,
    /// An arched opening's outline top over its middle at the footprint's `u` (`Opening::arch`); None a rectangle.
    top: Option<f32>,
}

impl Lobe {
    /// Under the open sky (`open_sky`, a roof's deck) the lobe is `open_lobe`'s, r.y of its height wide.
    fn new(r: Vec3f, roughness: f32, texel: f32, open_sky: bool) -> Lobe {
        let spread = (1.4 * roughness * roughness).min(1.2);
        let streak = 1.0 / r.y.max(0.15).sqrt();
        let (a, b) = if open_sky { open_lobe(spread, r) } else { (spread, (spread * streak).min(1.2)) };
        let across = vec3f(-r.z, 0.0, r.x);
        let across = if across.length() > 1.0e-6 { across.normalize() } else { vec3f(1.0, 0.0, 0.0) };
        Lobe { r, a: a.max(0.5 * texel), b: b.max(0.5 * texel), across, up: Vec3f::cross(r, across).normalize() }
    }

    /// The lobe from `o` where it meets `mouth`'s plane, its footprint to
    /// first order in its angles; None when its ray does not run out through
    /// that plane.
    fn on(&self, mouth: &Opening, o: Vec3f) -> Option<OnMouth> {
        let r = self.r;
        let along = r.dot(mouth.normal);
        if !(along < -1.0e-3) {
            return None;
        }
        let t = (mouth.center - o).dot(mouth.normal) / along;
        if !(t > 0.0) {
            return None;
        }
        let p = o + r * t - mouth.center;
        // How far the point on the plane moves as the ray turns toward `w`, per radian.
        let slide = |w: Vec3f| (w - r * (w.dot(mouth.normal) / along)) * t;
        let (sa, sb) = (slide(self.across) * self.a, slide(self.up) * self.b);
        let u = p.dot(mouth.u);
        Some(OnMouth {
            half: mouth.half,
            u,
            v: p.dot(mouth.v),
            du: sa.dot(mouth.u).abs() + sb.dot(mouth.u).abs(),
            dv: sa.dot(mouth.v).abs() + sb.dot(mouth.v).abs(),
            top: mouth.arch.as_ref().map(|arch| arch.roof(u) - mouth.half.y),
        })
    }
}

impl OnMouth {
    /// The share of the footprint inside the opening: its rectangle
    /// box-filtered over the footprint. The room is a box, so a ray that
    /// meets an opening's plane inside its rectangle leaves there. An arched
    /// end's: from its floor up to its outline over the footprint's middle.
    fn share(&self) -> f32 {
        match self.top {
            None => stripe(self.u, self.half.x, 2.0 * self.du) * stripe(self.v, self.half.y, 2.0 * self.dv),
            Some(top) => stripe(self.u, self.half.x, 2.0 * self.du) * stripe(self.v - 0.5 * (top - self.half.y), 0.5 * (top + self.half.y), 2.0 * self.dv),
        }
    }
}

/// One light of the mirror: its entry in the list the studio hands over
/// (`Room::with_mirror`'s `light`), its place, and the layer its wide lobes
/// read (None when no lobe on the floor is that wide); `first` is set on
/// the first light of its layer, which reads the layer for all of them.
struct MirrorLight {
    entry: usize,
    proxy: MirrorProxy,
    layer: Option<usize>,
    first: bool,
}

/// An equirect of one light alone, or of a few standing near one another
/// (`mirror_groups`), summed for blurring, `texel` radians a texel, looked
/// up at `proxy` (their places' mean).
struct MirrorLayer {
    proxy: MirrorProxy,
    table: LayerTable,
    texel: f32,
    /// Its light as one small source (`LayerPoint`): the long tail of a nested lobe is drawn from it. None for a
    /// layer that sums several lights (`mirror_groups`): their middle can lie between them, where there is no light,
    /// so their tail is read from the table.
    point: Option<LayerPoint>,
    /// Where its light stands (from the camera, metres), with the share of the layer's light each holds: a layer of
    /// one light its point's direction (`LayerPoint`) out to its place (`proxy`), weight 1; a layer of several each
    /// light's own middle out to its own place, weighted by its light (`facet_fresnel` takes their mean). Empty when
    /// none is known.
    centres: Vec<(Vec3f, f32)>,
}

/// A layer's light seen as one small source (`MirrorLayer::at`): where its light's middle lies on the layer (texels),
/// the light it holds (the sum of its texels) and how far round its middle that light lies (the rms, texels).
#[derive(Clone, Copy, Debug)]
struct LayerPoint {
    x: f64,
    y: f64,
    sum: [f64; 3],
    radius: f64,
}

impl LayerPoint {
    /// The middle, sum and spread of the light in an equirect `w` x `h` of which `data` holds the rows of `crop` (all
    /// of it, or its light's reach, black round it): its luminance-weighted mean direction, and the rms angle round it
    /// in texels.
    fn of(data: &[[f32; 4]], crop: LayerCrop, w: usize, h: usize) -> LayerPoint {
        let (mut mean, mut sum, mut weight) = (Vec3f::default(), [0.0f64; 3], 0.0f64);
        let dir = |i: usize| {
            let d = equirect_uv_to_dir([((crop.x0 + i % crop.w) as f32 + 0.5) / w as f32, ((crop.y0 + i / crop.w) as f32 + 0.5) / h as f32]);
            vec3f(d[0], d[1], d[2])
        };
        for (i, t) in data.iter().enumerate() {
            let l = luminance(vec3f(t[0], t[1], t[2]));
            if l > 0.0 {
                mean += dir(i) * l;
                weight += l as f64;
            }
            for c in 0..3 {
                sum[c] += t[c] as f64;
            }
        }
        let mean = if mean.length() > 0.0 { mean.normalize() } else { vec3f(0.0, 0.0, -1.0) };
        let mut spread = 0.0f64;
        if weight > 0.0 {
            for (i, t) in data.iter().enumerate() {
                let l = luminance(vec3f(t[0], t[1], t[2]));
                if l > 0.0 {
                    let a = dir(i).dot(mean).clamp(-1.0, 1.0).acos() as f64;
                    spread += a * a * l as f64;
                }
            }
            spread /= weight;
        }
        let uv = dir_to_equirect_uv([mean.x, mean.y, mean.z]);
        LayerPoint { x: uv[0] as f64 * w as f64, y: uv[1] as f64 * h as f64, sum, radius: spread.sqrt() / std::f64::consts::PI * h as f64 }
    }
}

/// The floor's mirror of the lights: each light, in the studio's order, and
/// the layers their wide lobes read (one per light up to MIRROR_LAYERS_MAX).
pub struct Mirror {
    lights: Vec<MirrorLight>,
    layers: Vec<MirrorLayer>,
    /// Under an open ceiling (a roof's floodlights, small and bright against the lobes they stand in) a layer is read
    /// through weighted nested boxes (`MirrorLayer::at`, `LOBE_NESTS`), so a lobe's image of a small light falls off
    /// smoothly into a long soft tail instead of standing as the box itself.
    nested: bool,
}

impl std::fmt::Debug for Mirror {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mirror").field("lights", &self.lights.len()).field("layers", &self.layers.len()).finish()
    }
}

/// What a weather leaves of a colour seen some way off (`Room::radiance`'s `veil`): `(d, t)` gives (k, s), a colour `c`
/// seen `t` metres along `d` showing as c k + s (`Weather::veil_parts_within_at`), so colours seen over one path share
/// its working out.
pub type Veil<'a> = dyn Fn(Vec3f, f32) -> (f32, Vec3f) + 'a;

/// What a view ray meets in the room.
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub t: f32,
    pub pos: Vec3f,
    /// Into the room.
    pub normal: Vec3f,
    /// The flat surface it lies on (FLOOR .. SOUTH, or an arched room's VAULT); None on a cove.
    plane: Option<usize>,
    /// It is an open wall: the ray leaves the room there.
    pub open: bool,
    /// What of a real window it is (`WindowPart`): none off them.
    pub window: WindowPart,
    /// A styled window's own paint there (`room_window::Styled`): its
    /// albedo, in place of the room's surfaces'.
    paint: Option<Vec3f>,
    /// The solid part standing in the room it lies on (`Room::parts`: a column, a beam); None off them.
    part: Option<u16>,
}

/// What a solid part standing in the room is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PartKind {
    /// A column from the floor to the ceiling: the walls' material and colour, with the painted band.
    Column,
    /// A beam under the ceiling: the ceiling's material and colour.
    Beam,
    /// A parapet's body (`RoomParams::parapet_wall_m`) along a closed wall, from its plane in: the walls' material.
    Parapet,
    /// The coping on a parapet's top: precast, a little lighter than the walls, proud of the parapet's face.
    Coping,
    /// A hut's walls (`RoomParams::huts`, its look `HutLook`): the walls' material, its door and its louvre.
    Hut,
    /// A hut's roof slab over its walls, overhanging them.
    HutRoof,
}

/// Where a hut's door and louvre stand (`RoomParams::huts`): the face each is in (its outward normal, map frame), the
/// door's foot (its middle at the floor) and the side of its latch along its face (+1 or -1: toward the face's
/// middle, the hinges by the corner the door stands nearer), the louvre face's middle at the floor, and the top of
/// the hut's walls.
#[derive(Clone, Copy, Debug)]
struct HutLook {
    door_out: Vec3f,
    door_foot: Vec3f,
    latch: f32,
    louvre_out: Vec3f,
    louvre_foot: Vec3f,
    top: f32,
    /// Its walls' paint where they are clad in steel sheet (`RoomHut::cladding`).
    cladding: Option<Vec3f>,
}

/// A solid box standing in the room (`RoomParams::columns`), its sides along the room's (map frame, metres from
/// the camera).
#[derive(Clone, Copy, Debug)]
struct Part {
    lo: Vec3f,
    hi: Vec3f,
    kind: PartKind,
    /// A hut's part: its hut, an index into `Room::huts` (0 for every other part).
    of: u16,
}

/// A parking deck's columns and beams in the box `min..max` (`RoomColumns`): the column lines half a bay either
/// side of the room's middle and on outward while a column stands clear of the wall by its own side; a beam across
/// the room over each row of columns and a shallower, narrower one along it over each line. A column the camera
/// would stand in (or within 0.4 m of) is left out.
fn deck_parts(columns: &RoomColumns, min: Vec3f, max: Vec3f) -> Vec<Part> {
    let half = 0.5 * columns.size_m;
    let mid = (min + max) * 0.5;
    let lines = |lo: f32, hi: f32, mid: f32, bay: f32| -> Vec<f32> {
        let mut at = Vec::new();
        let mut k = 0.5f32;
        while mid + k * bay + half + columns.size_m <= hi && mid - k * bay - half - columns.size_m >= lo {
            at.push(mid - k * bay);
            at.push(mid + k * bay);
            k += 1.0;
        }
        at.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        at
    };
    let (xs, zs) = (lines(min.x, max.x, mid.x, columns.bay_x_m), lines(min.z, max.z, mid.z, columns.bay_z_m));
    let mut parts = Vec::new();
    for &x in &xs {
        for &z in &zs {
            let clear = half + 0.4;
            if x.abs() < clear && z.abs() < clear {
                continue;
            }
            parts.push(Part { lo: vec3f(x - half, min.y, z - half), hi: vec3f(x + half, max.y, z + half), kind: PartKind::Column, of: 0 });
        }
    }
    if columns.beam_m > 0.0 && columns.beam_m < max.y - min.y {
        for &z in &zs {
            parts.push(Part { lo: vec3f(min.x, max.y - columns.beam_m, z - half), hi: vec3f(max.x, max.y, z + half), kind: PartKind::Beam, of: 0 });
        }
        let (rib_half, rib_m) = (0.6 * half, 0.6 * columns.beam_m);
        for &x in &xs {
            parts.push(Part { lo: vec3f(x - rib_half, max.y - rib_m, min.z), hi: vec3f(x + rib_half, max.y, max.z), kind: PartKind::Beam, of: 0 });
        }
    }
    parts
}

/// A roof's parts (`RoomParams::parapet_wall_m`, `RoomParams::huts`) in the box `min..max` whose closed walls stand
/// as a parapet `parapet` (the room's frame) where `open` leaves them: along each closed wall its body, as thick as
/// the setting from the wall's plane in, up to the coping's foot, and the coping over it, proud of its face; each hut
/// its walls and its roof slab, held inside the room and under its height, one standing on the camera (or within
/// 0.4 m of it) left out; and each hut's look.
fn roof_parts(p: &RoomParams, min: Vec3f, max: Vec3f, parapet: Option<f32>, open: &[bool; 6]) -> (Vec<Part>, Vec<HutLook>) {
    let mut parts = Vec::new();
    if let (Some(top), Some(wall_m)) = (parapet, p.parapet_wall_m) {
        let (foot, cap) = (top - COPING_DEEP_M, wall_m + COPING_PROUD_M);
        for (k, (plane, inward)) in [(WEST, (min.x, 1.0)), (EAST, (max.x, -1.0)), (NORTH, (min.z, 1.0)), (SOUTH, (max.z, -1.0))] {
            if open[k] || foot <= min.y {
                continue;
            }
            // (across the wall from its plane in; along it the whole wall)
            let across = |d: f32| (plane.min(plane + inward * d), plane.max(plane + inward * d));
            for (kind, (a, b), (y0, y1)) in [(PartKind::Parapet, across(wall_m), (min.y, foot)), (PartKind::Coping, across(cap), (foot, top))] {
                let (lo, hi) = if k == WEST || k == EAST { (vec3f(a, y0, min.z), vec3f(b, y1, max.z)) } else { (vec3f(min.x, y0, a), vec3f(max.x, y1, b)) };
                parts.push(Part { lo, hi, kind, of: 0 });
            }
        }
    }
    let mut looks = Vec::new();
    let mid = (min + max) * 0.5;
    // (east and north from the room's middle in the map's frame, where north is -z)
    let at = |[east, north]: [f32; 2]| vec3f(mid.x + east, min.y, mid.z - north);
    let out = |[east, north]: [f32; 2]| vec3f(east, 0.0, -north);
    for hut in p.huts.iter().flatten() {
        let c = at([hut.east_m, hut.north_m]);
        let lo = vec3f((c.x - 0.5 * hut.width_m).max(min.x), min.y, (c.z - 0.5 * hut.depth_m).max(min.z));
        let hi = vec3f((c.x + 0.5 * hut.width_m).min(max.x), (min.y + hut.height_m).min(max.y), (c.z + 0.5 * hut.depth_m).min(max.z));
        let clear = 0.4 + HUT_EAVES_M;
        let on_camera = lo.x - clear < 0.0 && hi.x + clear > 0.0 && lo.z - clear < 0.0 && hi.z + clear > 0.0;
        if !(hi.x - lo.x > 0.5 && hi.z - lo.z > 0.5 && hi.y - lo.y > 2.0 * HUT_ROOF_M) || on_camera {
            continue;
        }
        let of = looks.len() as u16;
        let top = hi.y - HUT_ROOF_M;
        parts.push(Part { lo, hi: vec3f(hi.x, top, hi.z), kind: PartKind::Hut, of });
        let eaves = vec3f(HUT_EAVES_M, 0.0, HUT_EAVES_M);
        parts.push(Part { lo: vec3f(lo.x, top, lo.z) - eaves, hi: hi + eaves, kind: PartKind::HutRoof, of });
        let half = (hi - lo) * 0.5;
        let centre = vec3f(0.5 * (lo.x + hi.x), min.y, 0.5 * (lo.z + hi.z));
        // (the door on the box as it stands, held inside the room)
        let held = RoomHut { east_m: centre.x - mid.x, north_m: mid.z - centre.z, width_m: 2.0 * half.x, depth_m: 2.0 * half.z, ..hut.clone() };
        let (door_foot, door_out) = held.door_foot();
        let (door_foot, door_out) = (at(door_foot), out(door_out));
        let along = vec3f(door_out.z.abs(), 0.0, door_out.x.abs());
        let latch = if (door_foot - centre).dot(along) > 0.0 { -1.0 } else { 1.0 };
        let louvre_out = out(hut.face_out(&hut.louvre));
        looks.push(HutLook {
            door_out,
            door_foot,
            latch,
            louvre_out,
            louvre_foot: centre + vec3f(louvre_out.x * half.x, 0.0, louvre_out.z * half.z),
            top,
            cladding: hut.cladding.map(rgb),
        });
    }
    (parts, looks)
}

/// What of a real window a ray meets (`Hit::window`): nothing of one, its
/// reveal (the wall's depth round it: the jambs, the head and the sill), its
/// frame or a bar (their faces and their sides), or a pane's glass, with how
/// much glass it holds (`RoomWindow::glass`: 0 an open hole).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum WindowPart {
    #[default]
    None,
    Reveal,
    Bar,
    Glass(f32),
    /// A styled window's frame, a sash or its bars (`room_window`).
    Frame,
    /// A styled window's surround on the wall's room face, a door's handles.
    Surround,
    /// A door's leaf.
    Door,
}

/// One open wall or real window (`Room::openings`): its middle, the way into
/// the room, its own axes along the wall (horizontal `u`, up `v`) and its half
/// sizes along them, metres, and the share of it that is open (`glass`: 1 for
/// an open wall, a real window's panes without its frame and bars). An
/// arched room's open end is its section's outline (`arch`) inside that
/// rectangle: the section's `a` along `u` from the middle, its `y` up `v`
/// from the rectangle's bottom.
#[derive(Clone, Copy, Debug)]
pub struct Opening {
    pub center: Vec3f,
    pub normal: Vec3f,
    pub u: Vec3f,
    pub v: Vec3f,
    pub half: Vec2f,
    pub glass: f32,
    pub arch: Option<ArchSection>,
}

/// The ground under a room whose floor side is open (`RoomParams::open_floor`)
/// at a floor point: its albedo, how much it mirrors and how blurred.
#[derive(Clone, Copy, Debug)]
pub struct GroundAt {
    pub albedo: Vec3f,
    pub gloss: f32,
    pub roughness: f32,
}

/// The scene's ground as a room standing on it reads it: a floor point (in the
/// room's frame, the camera at the origin) to the ground there, and the
/// ground's mean albedo (the bounce's). Shared with the outside it is read
/// from, so it reads the ground's near relief once that is handed in.
#[derive(Clone)]
pub struct Ground {
    pub at: std::sync::Arc<dyn Fn(Vec3f) -> GroundAt + Send + Sync>,
    pub mean: Vec3f,
    /// The road's guardrail where the ground has one, which runs on through the room.
    pub rail: Option<std::sync::Arc<GroundRail>>,
    /// The ground's own lights outside the room (a road's street lamps) where it has any: their irradiance at a point
    /// (the room's frame) on a face of normal `n` from the lamps whose head the third argument says the point sees.
    #[allow(clippy::type_complexity)]
    pub lamps: Option<std::sync::Arc<dyn Fn(Vec3f, Vec3f, &dyn Fn(Vec3f) -> bool) -> Vec3f + Send + Sync>>,
}

/// A guardrail along the ground's road as a room standing on it draws it (lib.rs `room_ground`): the outside draws
/// what of it lies past the room's box (`Env::street_lamps_over`), the room what stands inside, lit by the room's own
/// light.
pub struct GroundRail {
    /// What of the rail the look along `d` (unit, from the camera), `texel` radians wide, meets nearer than `reach`
    /// metres, each face it meets lit by `irradiance(point, normal)`: (the share of the texel it covers, the light it
    /// sends back over that share).
    #[allow(clippy::type_complexity)]
    pub seen: Box<dyn Fn(Vec3f, f32, f32, &dyn Fn(Vec3f, Vec3f) -> Vec3f) -> (f32, Vec3f) + Send + Sync>,
    /// The share of the room's light the beam keeps off the ground the look along `d` meets (`texel` wide): the soft
    /// dark under it.
    pub hidden: Box<dyn Fn(Vec3f, f32) -> f32 + Send + Sync>,
}

impl std::fmt::Debug for Ground {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ground").field("mean", &self.mean).finish()
    }
}

/// A real window (`RoomWindow`) as the room casts into it: the plane it lies
/// in (WEST .. SOUTH), its rectangle (`Opening`'s middle, axes and half
/// sizes), its frame's and bars' half width and its panes' size along `u` and `v`.
#[derive(Clone, Debug)]
struct RealWindow {
    plane: usize,
    center: Vec3f,
    u: Vec3f,
    v: Vec3f,
    half: Vec2f,
    bar: f32,
    pane: Vec2f,
    /// Out of the room, through the wall.
    out: Vec3f,
    /// The wall's thickness round it (its reveal), the frame's middle this far
    /// into it, and the frame's and bars' own depth.
    depth: f32,
    set: f32,
    bar_depth: f32,
    /// Its panes' glass (`RoomWindow::glass`).
    glass_amount: f32,
    /// A styled window or a door (`RoomWindow::is_plain` false): its own
    /// shape, which `trace` and `glass` then leave to it.
    styled: Option<Box<Styled>>,
}

impl RealWindow {
    /// What a ray from the room along `d` meets once it crosses the wall's
    /// inner face at `at` inside the window's rectangle: how much further it
    /// runs, the surface's normal and the part. The wall's depth makes a
    /// reveal round the window (the ray leaves the rectangle sideways before
    /// the frame: a jamb, the head or the sill); the frame and the bars stand
    /// `bar_depth` deep round `set` (their faces, and their sides where the
    /// ray crosses into one between its faces); past them the ray meets the
    /// pane's glass at `set`. None off the rectangle or for a ray going back.
    fn trace(&self, at: Vec3f, d: Vec3f) -> Option<(f32, Vec3f, WindowPart)> {
        let q = at - self.center;
        let (u0, v0) = (q.dot(self.u), q.dot(self.v));
        if !(u0.abs() <= self.half.x && v0.abs() <= self.half.y) {
            return None;
        }
        let dz = d.dot(self.out);
        if !(dz > 1.0e-6) {
            return None;
        }
        let (du, dv) = (d.dot(self.u), d.dot(self.v));
        let side = |c: f32, dc: f32, half: f32| {
            if dc > 1.0e-9 {
                (half - c) / dc
            } else if dc < -1.0e-9 {
                (-half - c) / dc
            } else {
                f32::INFINITY
            }
        };
        let (su, sv) = (side(u0, du, self.half.x), side(v0, dv, self.half.y));
        let (s_side, side_normal) = if su < sv { (su, self.u * -du.signum()) } else { (sv, self.v * -dv.signum()) };
        let front = (self.set - 0.5 * self.bar_depth).max(0.0) / dz;
        let back = (self.set + 0.5 * self.bar_depth).min(self.depth) / dz;
        if s_side < front {
            return Some((s_side.max(0.0), side_normal, WindowPart::Reveal));
        }
        if !self.opens(at + d * front) {
            return Some((front, -self.out, WindowPart::Bar));
        }
        if s_side < back {
            // the frame's inner edge, round the rectangle
            return Some((s_side, side_normal, WindowPart::Bar));
        }
        if !self.opens(at + d * back) {
            // a bar's side, the one the ray runs into between the faces
            let normal = if du.abs() * self.pane.y > dv.abs() * self.pane.x { self.u * -du.signum() } else { self.v * -dv.signum() };
            return Some((0.5 * (front + back), normal, WindowPart::Bar));
        }
        Some((self.set / dz, -self.out, WindowPart::Glass(self.glass_amount)))
    }

    /// The share of the light outside that comes in through its panes' glass (a
    /// clear pane's mean Fresnel loss, about a tenth, and a little absorption).
    fn transmission(&self) -> f32 {
        1.0 - 0.12 * self.glass_amount
    }

    /// A point in the window's own frame (`room_window`): along the wall, up, out through it.
    fn local(&self, p: Vec3f) -> Vec3f {
        let q = p - self.center;
        vec3f(q.dot(self.u), q.dot(self.v), q.dot(self.out))
    }

    fn local_dir(&self, d: Vec3f) -> Vec3f {
        vec3f(d.dot(self.u), d.dot(self.v), d.dot(self.out))
    }

    /// A direction of the window's own frame in the room's.
    fn world(&self, n: Vec3f) -> Vec3f {
        self.u * n.x + self.v * n.y + self.out * n.z
    }

    /// The share of the outside's light it lets through: a plain window's
    /// panes' share and its glass's transmission, a styled one's own.
    fn passes(&self) -> f32 {
        match &self.styled {
            Some(styled) => styled.share,
            None => self.glass() * self.transmission(),
        }
    }

    /// The share of its rectangle its panes leave open (its frame and bars closed).
    fn glass(&self) -> f32 {
        let (w, h) = (2.0 * self.half.x, 2.0 * self.half.y);
        let (open_w, open_h) = ((w - 2.0 * self.bar * (w / self.pane.x)).max(0.0), (h - 2.0 * self.bar * (h / self.pane.y)).max(0.0));
        (open_w * open_h / (w * h).max(1.0e-6)).clamp(0.0, 1.0)
    }

    /// The point `p` on its plane lies in one of its panes (off the frame and the bars).
    fn opens(&self, p: Vec3f) -> bool {
        let q = p - self.center;
        let (u, v) = (q.dot(self.u), q.dot(self.v));
        if !(u.abs() < self.half.x && v.abs() < self.half.y) {
            return false;
        }
        // where it lies in its pane, from the pane's lower left corner: a bar (half of one on each side of a line,
        // the frame's on the outer edges) takes `bar` from every edge
        let (iu, iv) = ((u + self.half.x).rem_euclid(self.pane.x), (v + self.half.y).rem_euclid(self.pane.y));
        iu > self.bar && iu < self.pane.x - self.bar && iv > self.bar && iv < self.pane.y - self.bar
    }
}

/// A bright disc outside (the sun, the moon) shining in through the open
/// walls: its direction (toward it), its angular radius and its irradiance
/// on a surface facing it.
#[derive(Clone, Copy, Debug)]
pub struct Daylight {
    pub dir: Vec3f,
    pub radius: f32,
    pub irradiance: Vec3f,
}

/// A grid of the smooth lights' irradiance over one of the room's planes
/// (`Room::with_grids`): `nu` x `nv` nodes `step` metres apart from (`u0`,
/// `v0`) in the plane's own coordinates (`plane_uv`). A light's light stops
/// sharply where its own plane crosses this one (behind its face it gives
/// none), which no grid follows: each cell that line crosses lists that
/// light (the cell's run of `kinked` from `kink_start[cell]`), and a lookup
/// there takes it out of the blend and adds it exactly. The lights too close
/// to the plane for GRID_NODES_MAX nodes are not in it (`apart`): a lookup
/// adds them exactly.
#[derive(Debug)]
struct PlaneGrid {
    u0: f32,
    v0: f32,
    step: f32,
    nu: usize,
    nv: usize,
    values: Vec<Vec3f>,
    /// The smooth lights (indices into `Room::lights`) summed per lookup on this plane.
    apart: Vec<u32>,
    /// Per cell ((nu - 1) x (nv - 1), row by row), where its lights start in
    /// `kinked`, and one past the last cell; empty when no cut crosses a cell.
    kink_start: Vec<u32>,
    /// The lights (indices into `Room::lights`) whose cut crosses each cell.
    kinked: Vec<u32>,
}

/// How near a wall's inner face a point must be for the wall's styled
/// openings to matter to it (`Room::reach`), as bounds on the point's place
/// along the wall's way out (`RealWindow::out`; the walls are axis-aligned,
/// so every opening of a wall has the same). A point further into the room
/// than `parts` lies beyond every surround, sill, cornice and handle of the
/// wall by a millimetre (`Styled::stands_in`), one further in than `recess`
/// lies in none of its recesses (`Styled::in_recess`' 2 mm, and a millimetre).
/// Infinite for a wall with nothing styled: every point is too far. A bound that is not a number stays one, and
/// then every point counts as near (`Room::near_walls`): nothing is left out on a doubt.
#[derive(Clone, Copy, Debug)]
struct WallReach {
    parts: f32,
    recess: f32,
}

impl WallReach {
    const NONE: WallReach = WallReach { parts: f32::INFINITY, recess: f32::INFINITY };

    /// The nearer of two bounds; not a number where either is.
    fn nearer(a: f32, b: f32) -> f32 {
        if a.is_nan() || b.is_nan() {
            f32::NAN
        } else {
            a.min(b)
        }
    }
}

/// A point's place along wall `k`'s way out of the room (WEST .. SOUTH): `p . out` for the wall's axis-aligned
/// `out` (`plane_normal(k) * -1`), read off its one component.
fn along_out(k: usize, p: Vec3f) -> f32 {
    match k {
        WEST => -p.x,
        EAST => p.x,
        NORTH => -p.z,
        _ => p.z,
    }
}

#[derive(Debug)]
pub struct Room {
    min: Vec3f,
    max: Vec3f,
    cove: f32,
    walls: CoveWalls,
    /// Which planes stand open (indexed as FLOOR .. SOUTH; the walls and the ceiling).
    open: [bool; 6],
    /// The closed walls' top where they stand only as a parapet (`RoomParams::parapet_m`): open above it. None: whole.
    parapet: Option<f32>,
    /// Where the room is a roof (`RoomParams::roof_eye`), the street's level under it (the room's frame): the ground
    /// outside its openings lies there. None: level with its floor.
    street: Option<f32>,
    /// The real windows in the closed walls (`RoomParams::windows`).
    real: Vec<RealWindow>,
    /// Some of them are styled (`RealWindow::styled`): their reveals take
    /// their daylight from their glass, and their surrounds stand in the room.
    styled: bool,
    /// Each plane's styled openings' reach into the room (`WallReach`), so a
    /// cast and a daylight lookup test only the openings of the walls they
    /// come near, in the list's order, in place of every opening of the room.
    reach: [WallReach; 6],
    /// The floor side stands open: the floor is the scene's ground (`ground`)
    /// in place of `floor`, where the ground has been handed in (`with_ground`).
    open_floor: bool,
    /// The scene's ground outside a hybrid room (`with_ground`): under an open
    /// floor the floor itself, and past the openings what the room's lights
    /// fall on out there (`lamps_outside`).
    ground: Option<Ground>,
    floor: Vec3f,
    wall: Vec3f,
    ceiling: Vec3f,
    /// What the floor, the walls and the ceiling are made of (`room_material`); None the flat colour.
    floor_material: Option<RoomMaterial>,
    wall_material: Option<RoomMaterial>,
    ceiling_material: Option<RoomMaterial>,
    /// How worn they are (`RoomParams::wear`).
    wear: f32,
    /// How many of the walls' cast panels sit out of true (`RoomParams::uneven_panels`).
    uneven: f32,
    /// The solid parts standing in the room (`RoomParams::columns`: a parking deck's columns and beams), the columns
    /// first.
    parts: Vec<Part>,
    /// Each part as a box with the cone round the camera that holds it (`reach_cone`), for its silhouette
    /// (`near_part_edge`).
    part_boxes: Vec<(Housing, Vec3f, f32)>,
    /// The painted band along the foot of the columns and the walls: its height over the floor (m) and its paint.
    band: Option<(f32, Vec3f)>,
    /// A roof's huts' doors and louvres (`RoomParams::huts`), as their parts name them (`Part::of`).
    huts: Vec<HutLook>,
    /// A roof's plant (`RoomParams::plant`, room_plant.rs): its solid parts in groups, a hit on one named past
    /// `parts` (`Hit::part` of `parts.len()` + its index); empty in any other room.
    plant: Plant,
    /// The plant's thin steel, one group an item: the cone round the camera that holds them all, and the rods.
    plant_rods: Vec<(Vec3f, f32, Vec<Rod>)>,
    /// The plant's cylinders with the cone round the camera that holds each, for their silhouettes (`near_part_edge`).
    plant_round: Vec<(usize, Vec3f, f32)>,
    /// The bay numbers on the columns and the level's mark on the walls (`RoomColumns::level`), if painted.
    marks: Option<Marks>,
    /// A car park's bays painted on the floor (`RoomParams::bays`), with its cars' marks and its drains.
    bays: Option<Bays>,
    /// A roof's helipads (plant items of kind "helipad", room_marks.rs `Helipad`): their paint and their lights.
    helipads: Vec<Helipad>,
    /// How the helipads' lights are seen (`with_night`): lit (0 by day, 1 after dusk), their glow's level in the night
    /// air and the night air's visibility (m).
    helipad_night: (f32, f32, f32),
    /// A parking deck's stalls for its oil stains (`room_material::oil_stains`): the middle of its column grid and
    /// its bays across and along; None in any other room (as where its level is not painted).
    stalls: Option<(Vec3f, f32, f32)>,
    /// A parking deck's service pipes under its slab (`lay_services`); None in any other room.
    services: Option<Services>,
    /// Standing water on the room's own floor, 0 dry to 1 (`RoomParams::puddles`).
    puddles: f32,
    /// The dew over the room's floor, 0 dry to 1 (`RoomParams::dew`, room_material::Weather::dew).
    dew: f32,
    gloss: f32,
    roughness: f32,
    bounce: f32,
    lights: Vec<RoomLight>,
    /// The lights whose beam nothing shapes (summed into the grids) and the others, as indices into `lights`.
    smooth: Vec<usize>,
    shaped: Vec<usize>,
    /// The discs outside shining in through the open walls.
    daylight: Vec<Daylight>,
    /// The open walls lighting the room, each with the outside's radiance through it.
    windows: Vec<(Opening, Vec3f)>,
    /// A room standing on the ground: each of `windows`' light split into what comes in from over the horizon (the sky)
    /// and from under it (the ground out there), for a face turned up or down. Empty for every other room.
    window_halves: Vec<(Vec3f, Vec3f)>,
    /// The even irradiance the room bounces round itself.
    ambient: Vec3f,
    rods: Vec<Rod>,
    /// The light fittings' bodies, one group per light (`HousingGroup`).
    housings: Vec<HousingGroup>,
    /// The ceiling grid's spacing, metres; None without one.
    grid: Option<f32>,
    /// Each plane's grid of the smooth lights' irradiance (`with_grids`), the vault's last; None sums them per lookup.
    grids: [Option<PlaneGrid>; 7],
    /// An arched room's section (`RoomParams::arch`): its walls are the box's east and west planes up to the
    /// springings, its ends the north and south planes inside its outline, and over them the vault (VAULT) in place of
    /// the ceiling. None: the box.
    arch: Option<ArchSection>,
    /// An arched room's steel, its skylights, and its purlins and girts (their spacing round the vault and albedo); each
    /// None without.
    steel: Option<Steel>,
    skylights: Option<Skylights>,
    purlins: Option<(f32, Vec3f)>,
    /// An arched room's hangar slab (`RoomArch::slab_joint_m`): its saw-cut joints' spacing; None: the floor as set.
    slab: Option<f32>,
    mirror: Option<Mirror>,
    /// The open walls (`openings`), for the floor's mirror of them.
    mouths: Vec<Opening>,
    /// The outside through them, OUTSIDE_W wide and padded, summed for
    /// blurring (`with_mirror`); None without an open wall or a glossy floor.
    outside: Option<SummedArea<3>>,
    /// The texel, radians, the floor's mirror was built for (`with_mirror`):
    /// the narrowest footprint a lookup filters its image of an open wall, of
    /// a disc out there and of a light drawn directly over. A lookup for a
    /// coarser map filters over that map's texel instead (`radiance`). A 2048
    /// wide map's until a mirror is put in.
    texel: f32,
    /// The lights standing on 3D stands on the floor (`with_floor_solids`): their shadows on it and their stands in its
    /// mirror. None in a room without any.
    standing: Option<Standing>,
}

/// The puddles' own seed (`room_material::puddles`), how much darker damp concrete is than dry, and the gloss its
/// film has at least. A damp film follows the concrete's own relief, so it is as rough as the dry floor: a stronger
/// sheen, never a sharp image (only standing water mirrors sharply). The floor's blurred mirror layers are sized for
/// that one roughness (`mirror_lobes`); a film of a roughness in between would draw a thin tube as a line.
const PUDDLE_SEED: u32 = 0x7a11_d0e5;
/// The seed of a parking deck's pooled water under a closed ceiling (`room_material::pooled`, round 4): its pools in
/// the bays round the camera's aisle, none under the camera, one reaching to 2 m north of it (where the near row of
/// battens mirrors in the water, as the engine's garage test looks for it).
const POOL_SEED: u32 = 0x26f4_1532;
const PUDDLE_DARKENS: f32 = 0.45;
const DAMP_GLOSS: f32 = 0.6;
/// The oil stains' own seed (`room_material::oil_stains`), how dark their soaked core and their spread leave the
/// concrete, how much of its sheen a dry stain loses (oil soaked into ground concrete is matt) and how much of a damp
/// film's (the oil sheds the water: the film breaks up over it into beads, a faint sheen in the damp floor's bright
/// one). Under standing water a stain only darkens the bottom: the water's mirror stays whole.
const OIL_SEED: u32 = 0x0d1e_5a21;
/// Since round 4 (the owner: stains that read at a glance) the core is darker and keeps a third of the concrete's
/// sheen (`OIL_MATT`: how much of it the soaked spread and the core lose; fresh oil is dark and slightly glossy), the
/// whole stain sheds a damp floor's film (oil-soaked concrete takes no water: a damp deck's bright sheen, which
/// otherwise hides the stains, breaks over them), and the tyres' tracks (`OIL_TRACKS`: how dark, how much of the
/// sheen they dull) run into every stall.
const OIL_CORE: f32 = 0.85;
const OIL_SPREAD: f32 = 0.5;
const OIL_MATT: (f32, f32) = (0.85, 0.65);
const OIL_SHED: f32 = 0.92;
const OIL_TRACKS: (f32, f32) = (0.3, 0.5);
/// The room's wear (`RoomParams::wear`) from which the stains are at their full depth: a new deck (0) has none, and
/// they deepen with the years up to this.
const OIL_FULL_WEAR: f32 = 0.5;
thread_local! {
    /// The last stains looked up (`Room::oil`): what they depend on and their (core, spread). A damp floor's texel asks
    /// for them twice, for its albedo and for its film.
    #[allow(clippy::type_complexity)]
    static OIL_AT: std::cell::Cell<((Vec3f, f32, Vec3f, Vec3f), (f32, f32, f32))> =
        const { std::cell::Cell::new(((Vec3f { x: f32::NAN, y: 0.0, z: 0.0 }, 0.0, Vec3f { x: 0.0, y: 0.0, z: 0.0 }, Vec3f { x: 0.0, y: 0.0, z: 0.0 }), (0.0, 0.0, 0.0))) };
}
/// Standing water's roughness, and how uneven a still indoor puddle is: its surface tilts by up to about this slope
/// (radians), from gradient noise of the two wavelengths (metres), the slab's own slow unevenness under the water. Its
/// longer wave is longer than a puddle, so a tube's image in it bends slowly once or twice and never wiggles.
/// Band-limited: a wave fades where a texel's footprint grows to a fair share of it (on a 2048 map the long one
/// some 25 m off at a grazing look, nearer in a narrower preview).
const WATER_ROUGHNESS: f32 = 0.02;
/// Under an open ceiling (a roof after rain, `room_material::wet_patches`) the wet concrete's film seen from afar, where
/// a texel holds many of the deck's slow waves (`FILM_SWELLS`): at most this rough, the mean of its slopes' mirrors, so
/// the lights streak in it and the sky shows in it at a graze, never a sharp image. Nearer, the film is a mirror
/// on the waves its texel resolves (`FILM_ROUGHNESS`), which the floor's mirror layers are sized for (`mirror_lobes`).
const WET_FILM_ROUGHNESS: f32 = 0.25;
/// A roof's wet film itself: water filling the floated concrete's fine relief is a near mirror (the owner's
/// rooftop_night: where a wet patch crosses a floodlight's column the light's own image stands in it, 0.4 degrees
/// across, 5 to 66 times the glare round it, where on the dry concrete beside it the column is 2.5 to 4 times its
/// glare and half as bright 1.2 to 3 degrees out). It lies on the deck's slow unevenness (falls toward the drains,
/// the pour's waves): slopes of about this much (radians, the noise's peak) at the two wavelengths (m), so a wet patch
/// shows the light where its slope sends the mirror there (his glints stand 4 degrees above to 7 below a flood's
/// mirror point) and the sky elsewhere. Band-limited: the waves a texel no longer resolves widen the film's lobe, up
/// to WET_FILM_ROUGHNESS when none is.
const FILM_ROUGHNESS: f32 = 0.15;
const FILM_SLOPE: f32 = 0.04;
const FILM_SWELLS: [f32; 2] = [3.0, 1.2];
/// A roof's plant's up faces (`gloss_of`): the gloss and roughness of weathered paint and galvanised steel, each piece
/// scaling it by its own (`room_plant::surface`: none over a fan's opening or a rubber pad).
const PLANT_GLOSS: f32 = 0.12;
const PLANT_ROUGHNESS: f32 = 0.5;
/// The plant's rods at least this thick (m) throw their shadow (`plant_rods_block`): the mast's legs and pole and a
/// tank's legs; a lattice's ties and a ladder's rungs, a few centimetres across, would be a broken line at a map's texel.
const PLANT_ROD_SHADOW_R: f32 = 0.03;
/// How dark a roof's wet patch is at its edge, as a share of its darkening deep in (`PUDDLE_DARKENS`).
const WET_EDGE: f32 = 0.8;
const WATER_SLOPE: f32 = 0.01;
const WATER_SWELLS: [f32; 2] = [6.0, 2.5];

fn rgb(c: [f32; 3]) -> Vec3f {
    vec3f(c[0], c[1], c[2])
}

fn mul(a: Vec3f, b: Vec3f) -> Vec3f {
    vec3f(a.x * b.x, a.y * b.y, a.z * b.z)
}

/// What a milky sheet (SKYLIGHT_REFLECT) set in a face of albedo `albedo` sends back where the face itself sends back
/// `c`: the light on the face is `c` over its albedo.
fn reflected(c: Vec3f, albedo: Vec3f) -> Vec3f {
    let back = |c: f32, a: f32| if a > 1.0e-4 { c * (SKYLIGHT_REFLECT / a) } else { 0.0 };
    vec3f(back(c.x, albedo.x), back(c.y, albedo.y), back(c.z, albedo.z))
}

use makepad_draw::smoothstep as smooth;

/// The share of the window `x - w/2 .. x + w/2` that lies inside `-half ..
/// half`: a stripe `2 half` wide box-filtered over a footprint `w` wide.
fn stripe(x: f32, half: f32, w: f32) -> f32 {
    if !(w > 1.0e-6) {
        return if x.abs() <= half { 1.0 } else { 0.0 };
    }
    let lo = (x - 0.5 * w).max(-half);
    let hi = (x + 0.5 * w).min(half);
    ((hi - lo) / w).max(0.0).min(1.0)
}

/// A room standing on the ground (an open floor: a tunnel, a bridge) as the ground outside it sees it: its box round the
/// camera (`Room::bounds`) and which of its faces are solid (its ceiling and its closed walls), so the ground past its
/// mouths lies in the shadow its roof or deck throws and under the sky it hides, as the room's own floor does up to
/// its mouths (`Room::daylight_on`).
#[derive(Clone, Copy, Debug)]
pub struct Shell {
    pub lo: Vec3f,
    pub hi: Vec3f,
    solid: [bool; 6],
    /// An arched room's section (`RoomParams::arch`): the shell is its prism, the walls and the vault, within the box.
    arch: Option<ArchSection>,
    /// The closed walls' top where they stand only as a parapet (`RoomParams::parapet_m`), open above it.
    parapet: Option<f32>,
    /// The irradiance the room's own lit faces give where they fill a face's whole sky (its bounce, `Room::bounce`):
    /// what the sky they hide is made up with.
    pub fill: Vec3f,
}

impl Shell {
    /// The shell of the room of `p`; None for a room that does not stand on the ground.
    pub fn new(p: &RoomParams) -> Option<Shell> {
        let p = p.clamped();
        if !p.open_floor() {
            return None;
        }
        let (lo, hi) = Room::bounds(&p);
        let [north, south, east, west] = p.open();
        let mut solid = [true; 6];
        (solid[FLOOR], solid[NORTH], solid[SOUTH], solid[EAST], solid[WEST]) = (false, !north, !south, !east, !west);
        solid[CEILING] = !p.open_ceiling();
        let parapet = p.parapet().map(|h| lo.y + h).filter(|&top| top < hi.y);
        let arch = p.arch.as_ref().map(|arch| ArchSection::new(p.width_m, arch.wall_m, p.height_m));
        Some(Shell { lo, hi, solid, arch, parapet, fill: Vec3f::default() })
    }

    /// Face `k`'s axis (0 x, 1 y, 2 z), the coordinate it lies at and its outward sign.
    fn face(&self, k: usize) -> (usize, f32, f32) {
        match k {
            FLOOR => (1, self.lo.y, -1.0),
            CEILING => (1, self.hi.y, 1.0),
            WEST => (0, self.lo.x, -1.0),
            EAST => (0, self.hi.x, 1.0),
            NORTH => (2, self.lo.z, -1.0),
            _ => (2, self.hi.z, 1.0),
        }
    }

    /// Whether a ray from `p` (outside the box) along `dir` (unit) meets a solid face: it enters through one, or
    /// enters through an opening and leaves through one.
    pub fn blocks(&self, p: Vec3f, dir: Vec3f) -> bool {
        self.blocks_within(p, dir, f32::INFINITY)
    }

    /// [`Self::blocks`] for the way from `p` to `q` (both outside the box): a solid face between them.
    pub fn blocks_to(&self, p: Vec3f, q: Vec3f) -> bool {
        let to = q - p;
        let reach = to.length();
        reach > 1.0e-6 && self.blocks_within(p, to * (1.0 / reach), reach)
    }

    /// [`Self::blocks`] within `reach` along the ray.
    fn blocks_within(&self, p: Vec3f, dir: Vec3f, reach: f32) -> bool {
        if let Some(arch) = &self.arch {
            return self.blocks_arched(arch, p, dir, reach);
        }
        let (o, d, lo, hi) = (arr3(p), arr3(dir), arr3(self.lo), arr3(self.hi));
        let (mut t0, mut t1) = (0.0f32, reach);
        let (mut enter, mut leave) = (None, None);
        for a in 0..3 {
            if d[a].abs() < 1.0e-9 {
                if o[a] < lo[a] || o[a] > hi[a] {
                    return false;
                }
                continue;
            }
            let (near, far) = if d[a] > 0.0 { ((lo[a] - o[a]) / d[a], (hi[a] - o[a]) / d[a]) } else { ((hi[a] - o[a]) / d[a], (lo[a] - o[a]) / d[a]) };
            if near > t0 {
                (t0, enter) = (near, Some((a, d[a] > 0.0)));
            }
            if far < t1 {
                (t1, leave) = (far, Some((a, d[a] > 0.0)));
            }
        }
        if !(t0 <= t1) {
            return false;
        }
        // (a face by its axis and whether the ray runs toward the axis' high side)
        let face = |a: usize, up: bool, entering: bool| match (a, up == entering) {
            (0, true) => WEST,
            (0, false) => EAST,
            (1, true) => FLOOR,
            (1, false) => CEILING,
            (_, true) => NORTH,
            (_, false) => SOUTH,
        };
        // (a wall is solid only up to its parapet's top, where it has one)
        let solid = |k: usize, t: f32| self.solid[k] && !(k >= WEST && self.parapet.is_some_and(|top| o[1] + d[1] * t > top));
        enter.is_some_and(|(a, up)| solid(face(a, up, true), t0)) || leave.is_some_and(|(a, up)| solid(face(a, up, false), t1))
    }

    /// [`Self::blocks_within`] for an arched room: the ray's stretch inside the section's prism, and whether the face it
    /// enters or leaves through is solid (the vault always is). The prism is the box's (its ends, its floor and walls)
    /// below the springings and the vault's circle inside the box over them, so the stretch is the box's part of the
    /// ray inside the circle joined with its part under the springings' plane (each an interval along it; the section is
    /// convex, so they join into one). A ray through the box over the vault (past the spandrels) is not kept; nor is
    /// one low beside a wall outside a high arch's circle.
    fn blocks_arched(&self, arch: &ArchSection, p: Vec3f, dir: Vec3f, reach: f32) -> bool {
        let (mut t0, mut t1) = (0.0f32, reach);
        let (mut enter, mut leave) = (None, None);
        let mut clip = |near: f32, far: f32, faces: (usize, usize)| {
            if near > t0 {
                (t0, enter) = (near, Some(faces.0));
            }
            if far < t1 {
                (t1, leave) = (far, Some(faces.1));
            }
        };
        let (o, d, lo, hi) = (arr3(p), arr3(dir), arr3(self.lo), arr3(self.hi));
        for (a, low, high) in [(0, WEST, EAST), (1, FLOOR, CEILING), (2, NORTH, SOUTH)] {
            if d[a].abs() < 1.0e-9 {
                if o[a] < lo[a] || o[a] > hi[a] {
                    return false;
                }
                continue;
            }
            let (ta, tb) = ((lo[a] - o[a]) / d[a], (hi[a] - o[a]) / d[a]);
            if d[a] > 0.0 { clip(ta, tb, (low, high)) } else { clip(tb, ta, (high, low)) }
        }
        if !(t0 <= t1) {
            return false;
        }
        let all = (f32::NEG_INFINITY, f32::INFINITY);
        // the vault's circle, in the section (across from the middle, up from the floor)
        let q = vec2f(p.x - 0.5 * (self.lo.x + self.hi.x), p.y - self.lo.y - arch.centre);
        let (qa, qb, qc) = (dir.x * dir.x + dir.y * dir.y, q.x * dir.x + q.y * dir.y, q.x * q.x + q.y * q.y - arch.radius * arch.radius);
        let circle = if qa > 1.0e-12 {
            let disc = qb * qb - qa * qc;
            (disc >= 0.0).then(|| ((-qb - disc.sqrt()) / qa, (-qb + disc.sqrt()) / qa))
        } else {
            (qc <= 0.0).then_some(all)
        };
        // under the springings' plane
        let springing = self.lo.y + arch.wall;
        let under = if dir.y.abs() > 1.0e-12 {
            let t = (springing - p.y) / dir.y;
            Some(if dir.y > 0.0 { (f32::NEG_INFINITY, t) } else { (t, f32::INFINITY) })
        } else {
            (p.y < springing).then_some(all)
        };
        // each within the box: its stretch and the faces it enters and leaves through (the vault where it is cut)
        let part = |(c0, c1): (f32, f32)| {
            let (s0, e0) = if c0 > t0 { (c0, Some(CEILING)) } else { (t0, enter) };
            let (s1, e1) = if c1 < t1 { (c1, Some(CEILING)) } else { (t1, leave) };
            (s0 <= s1).then_some((s0, s1, e0, e1))
        };
        let (enter, leave) = match (circle.and_then(part), under.and_then(part)) {
            (Some(c), Some(u)) => (if c.0 <= u.0 { c.2 } else { u.2 }, if c.1 >= u.1 { c.3 } else { u.3 }),
            (Some(c), None) => (c.2, c.3),
            (None, Some(u)) => (u.2, u.3),
            (None, None) => return false,
        };
        enter.is_some_and(|k| self.solid[k]) || leave.is_some_and(|k| self.solid[k])
    }

    /// The share of a look at the key along `key` (unit, its disc `disc` radians in radius) the shell keeps off the
    /// ground at `g` (the map's frame), averaged over the lookup's footprint there: `along` and `across` (unit, level)
    /// by `foot_along` and `foot_across` metres. Nine points over the footprint look at the disc's middle and the
    /// texel's middle at its rim; where they all agree that is the answer, else every point looks at five points of
    /// the disc. 0 for a key under the horizon.
    #[allow(clippy::too_many_arguments)]
    pub fn shadow(&self, g: Vec3f, key: Vec3f, disc: f32, along: Vec3f, foot_along: f32, across: Vec3f, foot_across: f32) -> f32 {
        if !(key.y > 0.0) {
            return 0.0;
        }
        let s1 = Vec3f::cross(key, vec3f(0.0, 1.0, 0.0)).normalize();
        let s2 = Vec3f::cross(key, s1);
        let at = |x: f32, y: f32| (key + (s1 * x + s2 * y) * disc).normalize();
        let rim = [at(0.7, 0.0), at(-0.7, 0.0), at(0.0, 0.7), at(0.0, -0.7)];
        let mut points = [Vec3f::default(); 9];
        for (k, p) in points.iter_mut().enumerate() {
            let (a, b) = ((k % 3) as f32 - 1.0, (k / 3) as f32 - 1.0);
            *p = g + along * (a * foot_along / 3.0) + across * (b * foot_across / 3.0);
        }
        let kept = points.map(|p| self.blocks(p, key));
        let middle = kept.iter().filter(|&&k| k).count();
        let edge = rim.iter().filter(|&&r| self.blocks(g, r)).count();
        if (middle == 0 && edge == 0) || (middle == 9 && edge == 4) {
            return middle as f32 / 9.0;
        }
        let looks = points.iter().zip(kept).map(|(&p, k)| (k as usize + rim.iter().filter(|&&r| self.blocks(p, r)).count()) as f32).sum::<f32>();
        looks / 45.0
    }

    /// The share of the sky's light on level ground at `g` (the map's frame, outside the box, on its floor's level or
    /// over it) the shell's solid faces keep off it: the form factor of the box's faces turned toward `g` that are
    /// solid, and of the openings turned toward it less what of the opposite opening shows through them; the strip
    /// over a parapet is such an opening under a closed ceiling and lets all its sky through under an open one. (An
    /// opening at a right angle to one the look comes in through, an open ceiling too, is taken for solid: no room
    /// standing on the ground had one before the open ceiling.)
    pub fn hidden(&self, g: Vec3f) -> f32 {
        let (p, lo, hi) = (arr3(g), arr3(self.lo), arr3(self.hi));
        let mut f = 0.0f32;
        for k in [CEILING, WEST, EAST, NORTH, SOUTH] {
            let (a, at, out) = self.face(k);
            // turned toward g: g lies on its outer side
            if !((p[a] - at) * out > 1.0e-4) {
                continue;
            }
            let (b, c) = ((a + 1) % 3, (a + 2) % 3);
            let rect = |lo_b: f32, hi_b: f32, lo_c: f32, hi_c: f32| {
                let corner = |vb: f32, vc: f32| {
                    let mut v = [0.0f32; 3];
                    (v[a], v[b], v[c]) = (at, vb, vc);
                    vec3f(v[0], v[1], v[2])
                };
                form_factor_up(g, [corner(lo_b, lo_c), corner(hi_b, lo_c), corner(hi_b, hi_c), corner(lo_b, hi_c)])
            };
            // (a wall standing as a parapet hides the sky only up to its top; the sky over it comes through)
            let top = |axis: usize, hi: f32| if axis == 1 && k >= WEST && self.solid[k] { self.parapet.map_or(hi, |top| hi.min(top)) } else { hi };
            f += rect(lo[b], top(b, hi[b]), lo[c], top(c, hi[c]));
            // Where the look comes in: the whole open face, or the strip over a parapet's top. Under an open ceiling
            // the strip lets all of its sky through; under a closed one it is an opening as an open wall is.
            // (`from`: a face's low bound along `axis`, standing at `y` along the height)
            let from = |axis: usize, y: f32| if axis == 1 { y } else { lo[axis] };
            let strip = self.parapet.filter(|&top| k >= WEST && self.solid[k] && top < hi[1]);
            let near_lo = match strip {
                _ if !self.solid[k] => lo[1],
                Some(top) if self.solid[CEILING] => {
                    f += rect(from(b, top), hi[b], from(c, top), hi[c]);
                    top
                }
                _ => continue,
            };
            // an opening: what of the opposite face shows through it, if that is open too, lets the sky through
            let opposite = match k {
                WEST => EAST,
                EAST => WEST,
                NORTH => SOUTH,
                SOUTH => NORTH,
                _ => FLOOR,
            };
            let (_, far, _) = self.face(opposite);
            // (of the opposite face what is open: all of it, or the strip over its parapet)
            let far_lo = match self.parapet.filter(|&top| opposite >= WEST && top < hi[1]) {
                _ if !self.solid[opposite] => lo[1],
                Some(top) => top,
                None => continue,
            };
            let s = (at - p[a]) / (far - p[a]);
            let (pb0, pb1) = (p[b] + (from(b, far_lo) - p[b]) * s, p[b] + (hi[b] - p[b]) * s);
            let (pc0, pc1) = (p[c] + (from(c, far_lo) - p[c]) * s, p[c] + (hi[c] - p[c]) * s);
            let (b0, b1, c0, c1) = (pb0.max(from(b, near_lo)), pb1.min(hi[b]), pc0.max(from(c, near_lo)), pc1.min(hi[c]));
            if b0 < b1 && c0 < c1 {
                f -= rect(b0, b1, c0, c1);
            }
        }
        f.clamp(0.0, 1.0)
    }
}

/// The form factor from a level face at `g`, turned up, to the quadrilateral `q` over it (its share of the light a
/// uniform sky behind `q` gives the face): Lambert's polygon formula.
fn form_factor_up(g: Vec3f, q: [Vec3f; 4]) -> f32 {
    let mut sum = 0.0f32;
    for i in 0..4 {
        let (a, b) = ((q[i] - g).normalize(), (q[(i + 1) % 4] - g).normalize());
        let c = Vec3f::cross(a, b);
        let len = c.length();
        if len > 1.0e-9 {
            sum += a.dot(b).clamp(-1.0, 1.0).acos() * (c.y / len);
        }
    }
    (sum / std::f32::consts::TAU).abs()
}

fn arr3(v: Vec3f) -> [f32; 3] {
    [v.x, v.y, v.z]
}

impl Room {
    /// The box the room of `p` (as clamp() holds it) fills round the camera at the origin: its lowest and highest
    /// corner.
    pub fn bounds(p: &RoomParams) -> (Vec3f, Vec3f) {
        let (w, d) = (p.width_m, p.depth_m);
        let (ox, oz) = (p.offset_x * w, p.offset_z * d);
        // The camera moved toward the east (+x) and the north (-z).
        let min = vec3f(-0.5 * w - ox, -p.camera_height_m, -0.5 * d + oz);
        let max = vec3f(0.5 * w - ox, p.height_m - p.camera_height_m, 0.5 * d + oz);
        (min, max)
    }

    /// The room of `p` (as clamp() holds it), without its lights yet
    /// (`with_lights`): its shape, its surfaces, its grid, its road and its open walls.
    pub fn new(p: &RoomParams) -> Room {
        let p = p.clamped();
        let (w, d) = (p.width_m, p.depth_m);
        let (min, max) = Room::bounds(&p);
        let walls = p.cove();
        // A cove never rounds more than half the room's smaller side or its height.
        let cove = if walls == CoveWalls::None { 0.0 } else { p.cove_m.min(0.45 * w.min(d)).min(0.9 * p.height_m) };
        let [north, south, east, west] = p.open();
        let mut open = [false; 6];
        (open[NORTH], open[SOUTH], open[EAST], open[WEST]) = (north, south, east, west);
        open[CEILING] = p.open_ceiling();
        let parapet = p.parapet().map(|h| min.y + h).filter(|&top| top < max.y);
        let arch = p.arch.as_ref().map(|arch| ArchSection::new(w, arch.wall_m, p.height_m));
        let real: Vec<RealWindow> = p.real_windows().iter().filter_map(|window| real_window(window, min, max, parapet, &open, arch.as_ref(), rgb(p.wall), rgb(p.floor))).collect();
        let styled = real.iter().any(|w| w.styled.is_some());
        let mut reach = [WallReach::NONE; 6];
        for w in &real {
            let Some(s) = &w.styled else { continue };
            let face = along_out(w.plane, w.center);
            let r = &mut reach[w.plane];
            r.recess = WallReach::nearer(r.recess, face - 3.0e-3);
            if let Some(stands_in) = s.stands_in() {
                r.parts = WallReach::nearer(r.parts, face - stands_in - 1.0e-3);
            }
        }
        let mut room = Room {
            min,
            max,
            cove,
            walls,
            open,
            parapet,
            street: p.roof_eye().map(|eye| -eye),
            real,
            styled,
            reach,
            open_floor: p.open_floor(),
            ground: None,
            floor: rgb(p.floor),
            wall: rgb(p.wall),
            ceiling: rgb(p.ceiling),
            floor_material: p.floor_material.as_deref().and_then(RoomMaterial::from_name),
            wall_material: p.wall_material.as_deref().and_then(RoomMaterial::from_name),
            ceiling_material: p.ceiling_material.as_deref().and_then(RoomMaterial::from_name),
            wear: p.wear.unwrap_or(ROOM_WEAR_DEFAULT),
            uneven: p.uneven_panels.unwrap_or(0.0),
            parts: Vec::new(),
            part_boxes: Vec::new(),
            band: p.columns.as_ref().filter(|columns| columns.band_m > 0.0).map(|columns| (columns.band_m, rgb(columns.band))),
            huts: Vec::new(),
            plant: Plant::default(),
            plant_rods: Vec::new(),
            plant_round: Vec::new(),
            marks: None,
            bays: p.bays.as_ref().map(|bays| Bays::new(bays, (min + max) * 0.5, p.wear.unwrap_or(ROOM_WEAR_DEFAULT))),
            helipads: p
                .plant
                .iter()
                .flatten()
                .filter(|item| room_plant::is_helipad(item))
                .map(|item| Helipad::new(item, (min + max) * 0.5, min.y, p.camera_height_m, p.wear.unwrap_or(ROOM_WEAR_DEFAULT)))
                .collect(),
            helipad_night: (0.0, 0.0, 1.0),
            stalls: None,
            services: None,
            puddles: p.puddles.unwrap_or(0.0),
            dew: p.dew.unwrap_or(0.0),
            gloss: p.floor_gloss,
            roughness: p.floor_roughness,
            bounce: p.bounce,
            lights: Vec::new(),
            smooth: Vec::new(),
            shaped: Vec::new(),
            daylight: Vec::new(),
            windows: Vec::new(),
            window_halves: Vec::new(),
            ambient: Vec3f::default(),
            rods: Vec::new(),
            housings: Vec::new(),
            // (an open ceiling has no pipe grid under it)
            grid: if p.ceiling_grid && !p.open_ceiling() { Some(p.grid_spacing_m) } else { None },
            grids: Default::default(),
            arch,
            steel: None,
            skylights: None,
            purlins: None,
            slab: None,
            mirror: None,
            mouths: Vec::new(),
            outside: None,
            texel: LINE_FOOT,
            standing: None,
        };
        room.mouths = room.openings();
        if let (Some(arch), Some(params)) = (room.arch, &p.arch) {
            room.hangar(&arch, params);
        }
        if let Some(columns) = &p.columns {
            room.parts = deck_parts(columns, min, max);
        }
        let (roof, huts) = roof_parts(&p, min, max, parapet, &open);
        room.parts.extend(roof);
        room.huts = huts;
        room.part_boxes = room
            .parts
            .iter()
            .map(|part| {
                let (centre, half) = ((part.lo + part.hi) * 0.5, (part.hi - part.lo) * 0.5);
                let (axis, cos_reach) = reach_cone(centre, half.length());
                (Housing { centre, axes: [vec3f(1.0, 0.0, 0.0), vec3f(0.0, 1.0, 0.0), vec3f(0.0, 0.0, 1.0)], half, albedo: Vec3f::default(), face: 0.0, dome: false }, axis, cos_reach)
            })
            .collect();
        if let Some(items) = p.plant.as_deref().filter(|items| !items.is_empty()) {
            room.plant = room_plant::build(items, min, max);
            room.plant_rods = room
                .plant
                .rods
                .iter()
                .map(|group| {
                    let rods: Vec<Rod> = group.iter().map(|&(a, b, radius, albedo)| Rod { albedo, ..Rod::new(a, b, radius) }).collect();
                    let (lo, hi) = group.iter().fold((Vec3f::all(f32::INFINITY), Vec3f::all(f32::NEG_INFINITY)), |(lo, hi), &(a, b, r, _)| {
                        (vec3f(lo.x.min(a.x.min(b.x) - r), lo.y.min(a.y.min(b.y) - r), lo.z.min(a.z.min(b.z) - r)), vec3f(hi.x.max(a.x.max(b.x) + r), hi.y.max(a.y.max(b.y) + r), hi.z.max(a.z.max(b.z) + r)))
                    });
                    let (axis, cos_reach) = if rods.is_empty() { (vec3f(0.0, 1.0, 0.0), 2.0) } else { reach_cone((lo + hi) * 0.5, 0.5 * (hi - lo).length()) };
                    (axis, cos_reach, rods)
                })
                .collect();
            for (i, part) in room.plant.parts.iter().enumerate() {
                let (centre, half) = ((part.lo + part.hi) * 0.5, (part.hi - part.lo) * 0.5);
                let (axis, cos_reach) = reach_cone(centre, half.length());
                match part.shape {
                    Shape::Box => room.part_boxes.push((Housing { centre, axes: [vec3f(1.0, 0.0, 0.0), vec3f(0.0, 1.0, 0.0), vec3f(0.0, 0.0, 1.0)], half, albedo: Vec3f::default(), face: 0.0, dome: false }, axis, cos_reach)),
                    Shape::Cylinder(_) => room.plant_round.push((i, axis, cos_reach)),
                }
            }
        }
        if let Some(columns) = &p.columns {
            if let Some(level) = columns.level {
                let middles: Vec<Option<(f32, f32)>> =
                    room.parts.iter().map(|part| (part.kind == PartKind::Column).then(|| (0.5 * (part.lo.x + part.hi.x), 0.5 * (part.lo.z + part.hi.z)))).collect();
                room.marks = Some(Marks::new(level, rgb(columns.band), room.wear, &middles, columns.size_m, columns.band_m, max.y - min.y));
                room.stalls = Some(((min + max) * 0.5, columns.bay_x_m, columns.bay_z_m));
            }
        }
        room
    }

    /// How far a ray from the camera along `d` (unit) runs to the room's surface.
    pub fn reach(&self, d: Vec3f) -> f32 {
        self.cast(Vec3f::default(), d).map_or(1.0, |hit| hit.t)
    }

    /// The point `p` in an arched room's section: across from its middle, up from the floor.
    fn across(&self, p: Vec3f) -> Vec2f {
        vec2f(p.x - 0.5 * (self.min.x + self.max.x), p.y - self.min.y)
    }

    /// The ceiling's height (the room's frame) over the point at `x` across: the vault's there in an arched room.
    fn roof_y(&self, x: f32) -> f32 {
        match &self.arch {
            Some(arch) => self.min.y + arch.roof(x - 0.5 * (self.min.x + self.max.x)),
            None => self.max.y,
        }
    }

    /// An arched room's hangar (`RoomArch`, the section `arch`): its ribs, one where each bay along the room meets the
    /// next (none in the end walls), a girder over each end wall's door (a real window down to the floor), its purlins
    /// and girts, and its skylights in the bays.
    fn hangar(&mut self, arch: &ArchSection, p: &RoomArch) {
        let length = self.max.z - self.min.z;
        let bays = (length / p.rib_bay_m.unwrap_or(5.0)).round().max(1.0) as usize;
        let bay = length / bays as f32;
        let ribs: Vec<f32> = if p.rib_bay_m.is_some() { (1..bays).map(|k| self.min.z + bay * k as f32).collect() } else { Vec::new() };
        // the ribs' web: a node at the crown, as many whole panels each way as the pitch fits
        let depth = p.rib_depth_m.unwrap_or(ROOM_RIB_DEPTH_DEFAULT_M);
        let half_round = 0.5 * arch.round_length();
        let pitch = half_round / (half_round / (RIB_PITCH * depth)).round().max(1.0);
        let rib = Truss { top: RIB_TOP, depth, chord: RIB_CHORD, web: RIB_WEB, pitch, phase: half_round, posts: true };
        // (a haunch no longer down its wall than the wall: none where the arc springs from the floor)
        let haunch = ((RIB_KNEE * depth).min(arch.wall), (RIB_KNEE * depth).min(0.5 * arch.length()));
        let leg = RIB_LEG * depth;
        // the west haunch (`Steel::rib_member`): its outer chord's nodes round the outline at the web's, from the one at
        // or under its foot to the one at or past its head; its inner chord's at the leg's depth up to its foot, along a
        // straight line from there to the vault's depth at its head, and at the vault's depth past it; a post at every
        // node and a diagonal across every panel, turned as the truss's are (`Truss::nearest_at`)
        let (foot, head) = (arch.wall - haunch.0, arch.wall + haunch.1);
        let (a, b) = (arch.round_point(foot, RIB_TOP + leg), arch.round_point(head, RIB_TOP + depth));
        let inner = |at: f32| {
            if at <= foot {
                arch.round_point(at, RIB_TOP + leg)
            } else if at >= head {
                arch.round_point(at, RIB_TOP + depth)
            } else {
                a + (b - a) * ((at - foot) / (head - foot))
            }
        };
        let outer = |at: f32| arch.round_point(at, RIB_TOP);
        let (k0, k1) = (((foot - rib.phase) / pitch).floor() as i32, ((head - rib.phase) / pitch).ceil() as i32);
        let node = |k: i32| rib.phase + k as f32 * pitch;
        let zone = (node(k0), node(k1));
        let mut members = vec![(inner(zone.0), a, RIB_CHORD), (a, b, RIB_CHORD), (b, inner(zone.1), RIB_CHORD)];
        for k in k0..=k1 {
            members.push((outer(node(k)), inner(node(k)), RIB_WEB));
        }
        for k in k0..k1 {
            members.push(if k.rem_euclid(2) == 0 { (outer(node(k)), inner(node(k + 1)), RIB_WEB) } else { (inner(node(k)), outer(node(k + 1)), RIB_WEB) });
        }
        // the deepest in from the outline a member reaches: at an end, or where it crosses the corner's bisector (the
        // depth from the wall and from the vault cross along it), found by halving
        let mut reach = RIB_TOP + depth;
        for &(s0, s1, half) in &members {
            let at = |u: f32| s0 + (s1 - s0) * u;
            let nearer_wall = |u: f32| {
                let q = at(u);
                arch.half - q.x.abs() < arch.under(q)
            };
            let (mut lo, mut hi) = (0.0f32, 1.0f32);
            if nearer_wall(lo) != nearer_wall(hi) {
                let first = nearer_wall(lo);
                for _ in 0..32 {
                    let mid = 0.5 * (lo + hi);
                    if nearer_wall(mid) == first {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
            }
            for u in [0.0, lo, hi, 1.0] {
                reach = reach.max(arch.inside(at(u)).0 + half);
            }
        }
        let centre = 0.5 * (self.min.x + self.max.x);
        let (tie_depth, tie_pitch) = (TIE_DEPTH * depth, |d: f32| bay / (bay / (RIB_PITCH * d)).round().max(1.0));
        let tie = |d: f32| Truss { top: 0.0, depth: d, chord: TIE_CHORD, web: TIE_WEB, pitch: tie_pitch(d), phase: 0.0, posts: true };
        let eave = arch.half - RIB_TOP - 0.5 * leg;
        let eave_tie = Truss { top: 0.0, depth: EAVE_TIE_DEPTH * depth, chord: EAVE_TIE_CHORD, web: EAVE_TIE_WEB, pitch: bay / (bay / EAVE_TIE_PANEL).round().max(1.0), phase: 0.0, posts: true };
        let rib_paint = rgb(p.rib_color.unwrap_or(ROOM_RIB_COLOR_DEFAULT));
        let eave_paint = p.purlin_m.map_or(rib_paint * EAVE_TIE_TONE, |_| rgb(p.purlin_color.unwrap_or(ROOM_PURLIN_COLOR_DEFAULT)));
        let ties = if ribs.is_empty() {
            Vec::new()
        } else {
            vec![(0.0, arch.crown - RIB_TOP, tie(tie_depth), rib_paint), (-eave, arch.wall - TIE_EAVE_DROP, eave_tie, eave_paint), (eave, arch.wall - TIE_EAVE_DROP, eave_tie, eave_paint)]
        };
        // fly braces from each rib's inner chord up to every other purlin round the vault clear of the haunches (the
        // crown's tie aside), one each way along the hall, and a strut along the hall from rib to rib at each one's foot;
        // the walls' columns in the middle of every bay
        let mut braces = Vec::new();
        if let (Some(spacing), Some(&first), Some(&last)) = (p.purlin_m, ribs.first(), ribs.last()) {
            let mid = 0.5 * arch.length();
            let n = ((mid - haunch.1) / spacing).floor().max(0.0) as i32;
            for k in (-n..=n).filter(|k| k % 2 == 0 && *k != 0) {
                let s = mid + k as f32 * spacing;
                let foot = arch.round_point(arch.wall + s, RIB_TOP + depth);
                let head = arch.round_point(arch.wall + s, RIB_TOP - 0.5 * RIB_CHORD);
                let (foot, head) = (vec2f(centre + foot.x, self.min.y + foot.y), vec2f(centre + head.x, self.min.y + head.y));
                for &z in &ribs {
                    for side in [-1.0, 1.0] {
                        braces.push(Rod::new(vec3f(foot.x, foot.y, z), vec3f(head.x, head.y, z + side * FLY_REACH * depth), FLY_RADIUS));
                    }
                }
                braces.push(Rod::new(vec3f(foot.x, foot.y, first), vec3f(foot.x, foot.y, last), STRUT_RADIUS));
            }
        }
        let columns: Vec<f32> = if ribs.is_empty() { Vec::new() } else { (0..bays).map(|k| self.min.z + bay * (k as f32 + 0.5)).collect() };
        let girders: Vec<(f32, f32, Truss)> = match p.girder_m {
            Some(girder) => self
                .real
                .iter()
                .filter(|w| (w.plane == NORTH || w.plane == SOUTH) && w.center.y - w.half.y <= self.min.y + 0.05)
                .map(|w| {
                    let z = if w.plane == NORTH { self.min.z + GIRDER_IN } else { self.max.z - GIRDER_IN };
                    let span = 2.0 * arch.half;
                    let pitch = span / (span / girder).round().max(1.0);
                    let truss = Truss { top: GIRDER_CHORD, depth: (girder - 2.0 * GIRDER_CHORD).max(GIRDER_CHORD), chord: GIRDER_CHORD, web: GIRDER_WEB, pitch, phase: 0.0, posts: true };
                    (z, w.center.y + w.half.y - self.min.y + girder, truss)
                })
                .collect(),
            None => Vec::new(),
        };
        // each girder's door: a jamb column either side in the girder's plane up to its head, and its sliding leaves
        // parked against the end wall either side, stacked, the one nearest the wall reaching furthest into the opening
        let (mut jambs, mut leaves) = (Vec::new(), Vec::new());
        if p.girder_m.is_some() {
            for w in self.real.iter().filter(|w| (w.plane == NORTH || w.plane == SOUTH) && w.center.y - w.half.y <= self.min.y + 0.05) {
                let (end, inward) = if w.plane == NORTH { (self.min.z, 1.0) } else { (self.max.z, -1.0) };
                let top = w.center.y + w.half.y - self.min.y;
                let (west, east) = (w.center.x - w.half.x, w.center.x + w.half.x);
                jambs.push((end + inward * GIRDER_IN, west - JAMB_HALF, top));
                jambs.push((end + inward * GIRDER_IN, east + JAMB_HALF, top));
                for (k, &(off, reach)) in LEAVES.iter().enumerate() {
                    let z = end + inward * off;
                    leaves.push((z, self.min.x, west + reach, top, k));
                    leaves.push((z, east - reach, self.max.x, top, k));
                }
            }
        }
        if !ribs.is_empty() || !girders.is_empty() {
            let albedo = rgb(p.rib_color.unwrap_or(ROOM_RIB_COLOR_DEFAULT));
            self.steel = Some(Steel { rib, ribs, leg, zone, haunch: members, reach, ties, braces, columns, girders, jambs, leaves, albedo });
        }
        self.slab = p.slab_joint_m;
        self.purlins = p.purlin_m.map(|spacing| (spacing, rgb(p.purlin_color.unwrap_or(ROOM_PURLIN_COLOR_DEFAULT))));
        if let Some(sky) = &p.skylights {
            // each row's middle `at` of the way from the crown down to where a panel's edge meets the springing
            let mid = 0.5 * arch.length();
            let off = sky.at * (mid - 0.5 * sky.round_m).max(0.0);
            self.skylights = Some(Skylights {
                rows: [mid - off, mid + off],
                half: vec2f(0.5 * sky.along_m.min(bay - 0.4).max(0.1), 0.5 * sky.round_m.min(mid)),
                bay,
                start: self.min.z,
                bays,
                tint: rgb(sky.tint),
                glass: sky.glass,
                glow: [Vec3f::default(); 2],
            });
        }
    }

    /// An arched room's skylight rows as the room's light sees them (`with_skylight_light`): each a strip the room's
    /// length along its row, flat on the vault's tangent at its middle and drawn SKYLIGHT_LIFT out past it, facing into
    /// the room. Empty without skylights.
    pub fn skylight_rows(&self) -> Vec<Opening> {
        let Some(sky) = &self.skylights else { return Vec::new() };
        let mid = 0.5 * (self.min.z + self.max.z);
        sky.rows
            .iter()
            .map(|&s| {
                let n = self.vault_normal(s);
                let center = self.plane_point(VAULT, mid, s) - n * SKYLIGHT_LIFT;
                let half = vec2f(0.5 * (self.max.z - self.min.z), sky.half.y);
                Opening { center, normal: n, u: vec3f(0.0, 0.0, 1.0), v: vec3f(-n.y, n.x, 0.0), half, glass: 1.0, arch: None }
            })
            .collect()
    }

    /// An arched room's skylights lit by the outside, after `with_daylight`: `skies` each row's (`skylight_rows`) outside
    /// light (`Opening::daylight`, the discs left out), and the `discs` (`Daylight`) as the row faces them, both
    /// spread by the milky glass, `glass` of them through it and tinted. Each row then lights the room as its strip at
    /// its panels' mean light (their share of it).
    pub fn with_skylight_light(mut self, skies: &[Vec3f], discs: &[Daylight]) -> Room {
        let rows = self.skylight_rows();
        let Some(sky) = &self.skylights else { return self };
        let length = self.max.z - self.min.z;
        let mut glow = [Vec3f::default(); 2];
        let mut strips = Vec::new();
        for (r, (row, mean)) in rows.iter().zip(skies).enumerate() {
            let discs = discs.iter().filter(|d| luminance(d.irradiance) > 0.0).fold(Vec3f::default(), |e, d| e + d.irradiance * (-row.normal).dot(d.dir).max(0.0));
            glow[r] = mul(*mean + discs * std::f32::consts::FRAC_1_PI, sky.tint) * sky.glass;
            let fill = sky.panels(r) as f32 * 2.0 * sky.half.x / length;
            if luminance(glow[r]) > 0.0 {
                strips.push((*row, glow[r] * fill));
            }
        }
        if let Some(sky) = self.skylights.as_mut() {
            sky.glow = glow;
        }
        self.windows.extend(strips);
        self
    }

    /// An arched room's purlins at `hit` on its vault and girts on its walls (`RoomArch::purlin_m`), seen at a
    /// footprint `foot`: how much of it a purlin or a girt covers, and how much the shadow it throws on the cladding
    /// beside it (toward the springing, under a girt). Nothing elsewhere.
    fn purlin_cover(&self, hit: &Hit, foot: f32) -> (f32, f32) {
        let (Some((spacing, _)), Some(arch)) = (self.purlins, &self.arch) else { return (0.0, 0.0) };
        let shadow = |off: f32| stripe(off - PURLIN_HALF - 0.5 * PURLIN_SHADOW.0, 0.5 * PURLIN_SHADOW.0, foot);
        match hit.plane {
            Some(VAULT) => {
                let x = self.uv(VAULT, hit.pos).1 - 0.5 * arch.length();
                let off = x - (x / spacing).round() * spacing;
                (stripe(off, PURLIN_HALF, foot), shadow(if x < 0.0 { -off } else { off }))
            }
            Some(k) if (WEST..=SOUTH).contains(&k) && hit.window == WindowPart::None => {
                let y = hit.pos.y - self.min.y;
                let off = y - (y / GIRT_STEP).round() * GIRT_STEP;
                if y < 0.5 * GIRT_STEP {
                    return (0.0, 0.0);
                }
                (stripe(off, PURLIN_HALF, foot), shadow(-off))
            }
            _ => (0.0, 0.0),
        }
    }

    /// `surface` at `hit` under an arched room's purlins and girts (`purlin_cover`): their paint over what they cover,
    /// the cladding darker in their shadow.
    fn purlined(&self, surface: Surface, hit: &Hit, foot: f32) -> Surface {
        let Some((_, paint)) = self.purlins else { return surface };
        let (cover, shadow) = self.purlin_cover(hit, foot);
        if !(cover > 0.0 || shadow > 0.0) {
            return surface;
        }
        let albedo = surface.albedo * (1.0 - PURLIN_SHADOW.1 * shadow);
        // (a girt is the walls' own sheet steel, bent: half way to the purlins' paint)
        let cover = if hit.plane == Some(VAULT) { cover } else { 0.5 * cover };
        Surface { albedo: albedo + (paint - albedo) * cover, ..surface }
    }

    /// An arched room's skylight panels over `c` (what the vault at `hit` sends back), seen at a footprint `foot`: each
    /// panel's milky light (`Skylights::glow`), a little uneven from panel to panel, dirtier toward its lower edge and in
    /// patches, darker at its lapped edge; a purlin in front of it (`covered` of the footprint) hides it. A footprint
    /// reaching past the bay (the floor's blurred mirror of the vault: `mirrored_room`'s, metres wide) takes the panels
    /// of the bays either side as well, so a panel's blurred image runs on over the rib and is never cut at it.
    fn skylit(&self, hit: &Hit, foot: f32, covered: f32, c: Vec3f) -> Vec3f {
        let (Some(sky), Some(arch)) = (&self.skylights, &self.arch) else { return c };
        // (a side wall's or an end wall's point as the vault unrolled on past its crease, so the floor's blurred mirror
        // of a panel near the springing or the end runs on over the crease and is never cut at it; a footprint as
        // narrow as the camera's never reaches a panel from there)
        let (z, s) = match hit.plane {
            Some(VAULT) => self.uv(VAULT, hit.pos),
            Some(k) if hit.window == WindowPart::None && (k == WEST || k == EAST) => {
                let below = (arch.wall - (hit.pos.y - self.min.y)).max(0.0);
                (hit.pos.z, if k == WEST { -below } else { arch.length() + below })
            }
            Some(k) if hit.window == WindowPart::None && (k == NORTH || k == SOUTH) => {
                let across = self.across(hit.pos);
                let under = arch.under(across).max(0.0);
                let out = if hit.pos.z > 0.5 * (self.min.z + self.max.z) { under } else { -under };
                (hit.pos.z + out, arch.s_at(across))
            }
            _ => return c,
        };
        let at = ((z - sky.start) / sky.bay).floor();
        let mut out = c;
        // (this bay's panel first, then the neighbours' where the footprint reaches them: one panel alone is the
        // same sum as before)
        for j in [at, at - 1.0, at + 1.0] {
            if !(j >= 0.0 && (j as usize) < sky.bays) {
                continue;
            }
            let r = j as usize % 2;
            let (dz, ds) = (z - (sky.start + (j + 0.5) * sky.bay), s - sky.rows[r]);
            let cover = stripe(dz, sky.half.x, foot) * stripe(ds, sky.half.y, foot) * (1.0 - covered);
            if !(cover > 0.0) {
                continue;
            }
            let h = crate::noise::hash3_u32(j as i32, r as i32, 97, 0x5c7a_11e5);
            let rim = (sky.half.x - dz.abs()).min(sky.half.y - ds.abs());
            // (its lower edge: toward the springing, away from the crown)
            let down = 0.5 + 0.5 * (ds / sky.half.y) * if r == 0 { -1.0 } else { 1.0 };
            let dirt = smooth(-0.15, 0.45, fbm(z, s, 0.8, 3, foot, h) + 0.25 * down - 0.1);
            let shade = (0.88 + 0.24 * h01(h, 1)) * (1.0 - 0.3 * dirt) * (1.0 - 0.35 * stripe(rim - 0.5 * SKYLIGHT_EDGE, 0.5 * SKYLIGHT_EDGE, foot));
            out += ((sky.glow[r] + reflected(c, self.ceiling)) * shade - c) * cover;
        }
        out
    }

    /// An arched room's eave strips over `c` (what a side wall at `hit` sends back), seen at a footprint `foot`: a band
    /// of translucent sheet EAVE_STRIP high under each springing, glowing with the skylights' light (`Skylights::glow`)
    /// a little unevenly, and a row of brighter dots along its top. Only with skylights.
    fn eaved(&self, hit: &Hit, foot: f32, c: Vec3f) -> Vec3f {
        let (Some(sky), Some(arch)) = (&self.skylights, &self.arch) else { return c };
        if !matches!(hit.plane, Some(WEST) | Some(EAST)) || hit.window != WindowPart::None {
            return c;
        }
        let below = arch.wall - (hit.pos.y - self.min.y);
        let cover = stripe(below - 0.5 * EAVE_STRIP, 0.5 * EAVE_STRIP, foot);
        if !(cover > 0.0) {
            return c;
        }
        let glow = (sky.glow[0] + sky.glow[1]) * (0.5 * EAVE_GLOW);
        let z = hit.pos.z;
        let side = if hit.plane == Some(WEST) { 0x51 } else { 0x52 };
        let shade = 0.8 + 0.25 * fbm(z, below, 1.5, 2, foot, HANGAR_SEED ^ side);
        let off = z - (z / EAVE_DOTS.0).round() * EAVE_DOTS.0;
        let dots = stripe(off, EAVE_DOTS.1, foot) * stripe(below - 2.0 * EAVE_DOTS.1, EAVE_DOTS.1, foot);
        c + ((glow * (1.0 + (EAVE_DOTS.2 - 1.0) * dots) + reflected(c, self.wall)) * shade - c) * cover
    }

    /// The open walls, each a rectangle the width of the wall from the top of
    /// its floor cove (the floor, where none curves up into it) to the ceiling,
    /// and over a parapet the closed walls from its top to the ceiling; then an
    /// open ceiling, the room's whole top; then the real windows. An arched
    /// room's open end is its section's outline (`Opening::arch`).
    pub fn openings(&self) -> Vec<Opening> {
        let (lo, hi) = (self.min, self.max);
        let mid = (lo + hi) * 0.5;
        let half = (hi - lo) * 0.5;
        let up = vec3f(0.0, 1.0, 0.0);
        let ceiling = self.open[CEILING].then(|| Opening {
            center: vec3f(mid.x, hi.y, mid.z),
            normal: vec3f(0.0, -1.0, 0.0),
            u: vec3f(1.0, 0.0, 0.0),
            v: vec3f(0.0, 0.0, 1.0),
            half: vec2f(half.x, half.z),
            glass: 1.0,
            arch: None,
        });
        (WEST..=SOUTH)
            .filter_map(|k| {
                let coved = self.walls == CoveWalls::All || (self.walls == CoveWalls::Back && k == NORTH);
                let floor = lo.y + if coved { self.cove } else { 0.0 };
                let bottom = if self.open[k] { floor } else { self.parapet?.max(floor) };
                Some((k, bottom))
            })
            .map(|(k, bottom)| {
                let (y, half_y) = (0.5 * (bottom + hi.y), 0.5 * (hi.y - bottom));
                let (normal, center, u, half_u) = match k {
                    WEST => (vec3f(1.0, 0.0, 0.0), vec3f(lo.x, y, mid.z), vec3f(0.0, 0.0, 1.0), half.z),
                    EAST => (vec3f(-1.0, 0.0, 0.0), vec3f(hi.x, y, mid.z), vec3f(0.0, 0.0, 1.0), half.z),
                    NORTH => (vec3f(0.0, 0.0, 1.0), vec3f(mid.x, y, lo.z), vec3f(1.0, 0.0, 0.0), half.x),
                    _ => (vec3f(0.0, 0.0, -1.0), vec3f(mid.x, y, hi.z), vec3f(1.0, 0.0, 0.0), half.x),
                };
                Opening { center, normal, u, v: up, half: vec2f(half_u, half_y), glass: 1.0, arch: self.arch }
            })
            .chain(ceiling)
            .chain(self.real.iter().map(|w| Opening { center: w.center, normal: plane_normal(w.plane), u: w.u, v: w.v, half: w.half, glass: w.passes(), arch: None }))
            .collect()
    }

    /// The scene's ground round a hybrid room: past its openings the room's
    /// lights light it (`lamps_outside`), and with the floor side open the
    /// floor reads its albedo, gloss and roughness from it. Before the lights
    /// (`with_lights`), whose bounce takes the ground's mean albedo.
    pub fn with_ground(mut self, ground: Ground) -> Room {
        self.ground = Some(ground);
        self
    }

    /// The ground the floor is, where the room stands on it (an arched room with its own slab, `RoomArch::slab_joint_m`,
    /// a hangar, stands on the ground outside it and keeps its slab inside).
    fn floor_ground(&self) -> Option<&Ground> {
        if self.open_floor && self.slab.is_none() { self.ground.as_ref() } else { None }
    }

    /// The even irradiance the room bounces round itself.
    pub fn bounce(&self) -> Vec3f {
        self.ambient
    }

    /// The room's floor is the scene's ground (`with_ground`).
    pub fn on_ground(&self) -> bool {
        self.open_floor
    }

    /// A real window where a window light (a fake window) is seen: on the
    /// closed wall the camera sees along `d` (unit, the light's middle),
    /// `width_rad` x `height_rad` across as the camera sees it there, with
    /// `panes` and a `frame_m` frame. None when `d` meets the floor, the
    /// ceiling or an open wall.
    pub fn window_seen(&self, d: Vec3f, width_rad: f32, height_rad: f32, panes: (u32, u32), frame_m: f32) -> Option<RoomWindow> {
        let hit = self.cast(Vec3f::default(), d)?;
        let plane = hit.plane?;
        if !(WEST..=SOUTH).contains(&plane) || self.open_at(plane, hit.pos.y) {
            return None;
        }
        let mid = (self.min + self.max) * 0.5;
        let p = hit.pos;
        // `RoomWindow::along_m`: toward the east on the north and south walls, toward the north (-z) on the others
        let (wall, along) = match plane {
            NORTH => ("north", p.x - mid.x),
            SOUTH => ("south", p.x - mid.x),
            EAST => ("east", mid.z - p.z),
            _ => ("west", mid.z - p.z),
        };
        let (width, height) = (2.0 * hit.t * (0.5 * width_rad).tan(), 2.0 * hit.t * (0.5 * height_rad).tan());
        let window = RoomWindow {
            wall: wall.to_string(),
            along_m: along,
            sill_m: (p.y - self.min.y - 0.5 * height).max(0.0),
            width_m: width,
            height_m: height,
            panes_x: panes.0.max(1),
            panes_y: panes.1.max(1),
            frame_m,
            ..RoomWindow::default()
        };
        Some(window.clamped())
    }

    /// [`Self::with_daylight`] for a room standing on the ground, each opening's light also as its two halves
    /// (`Opening::daylight_halves`: over the horizon, under it): a mouth at the road's level shows its floor only the sky
    /// (it is the floor's horizon) and its ceiling only the ground beyond, where the mean of both lit them alike.
    pub fn with_daylight_halves(mut self, windows: Vec<(Opening, Vec3f, (Vec3f, Vec3f))>, daylight: Vec<Daylight>) -> Room {
        let kept: Vec<_> = windows.into_iter().filter(|(_, radiance, _)| luminance(*radiance) > 0.0).collect();
        self.window_halves = kept.iter().map(|w| w.2).collect();
        self.with_daylight(kept.into_iter().map(|(opening, radiance, _)| (opening, radiance)).collect(), daylight)
    }

    /// The outside's light through the open walls: `windows`, each opening
    /// (`openings`) with the radiance of the outside through it
    /// (`Opening::daylight`), and the discs out there (`Daylight`). Their
    /// light enters the bounce through the openings.
    pub fn with_daylight(mut self, windows: Vec<(Opening, Vec3f)>, daylight: Vec<Daylight>) -> Room {
        if self.window_halves.len() != windows.len() {
            self.window_halves.clear();
        }
        self.windows = windows.into_iter().filter(|(_, radiance)| luminance(*radiance) > 0.0).collect();
        self.daylight = daylight.into_iter().filter(|d| luminance(d.irradiance) > 0.0).collect();
        self
    }

    /// Where the axis of a light in a cone (`RoomLight::cone`) meets the room, as a pool: a Lambertian face lifted
    /// POOL_LIFT off the surface there, facing out of it, as wide as the cone's half power reaches (its near term), its
    /// intensity left for the caller; and the surface's albedo. None where the axis leaves the room (an opening, a
    /// window) or meets nothing.
    fn pool_of(&self, l: &RoomLight) -> Option<(RoomLight, Vec3f)> {
        let hit = self.cast(l.pos, l.normal)?;
        if hit.window != WindowPart::None || (hit.open && hit.plane != Some(FLOOR)) {
            return None;
        }
        let albedo = match hit.plane {
            Some(FLOOR) => self.floor_ground().map_or(self.floor, |g| g.mean),
            Some(CEILING) | Some(VAULT) => self.ceiling,
            _ => self.wall,
        };
        // (the face's cosine times cos^k: half power where cos^(k + 1) is a half)
        let half_cos = 0.5f32.powf(1.0 / (l.cone + 1.0));
        let reach = hit.t * (1.0 - half_cos * half_cos).max(0.0).sqrt() / half_cos.max(1.0e-3);
        let pool = RoomLight { pos: hit.pos + hit.normal * POOL_LIFT, normal: hit.normal, intensity: Vec3f::default(), near: reach * reach, entry: l.entry, shaped_beam: false, omni: false, cone: 0.0 };
        Some((pool, albedo))
    }

    /// The mean of `share(hit)` over LOBE_WAYS ways out of `from` round `axis`, laid as a lobe of cos^n throws its
    /// light (so each way carries the same share of it); a way that meets nothing counts as `share(None)`.
    fn lobe_share(&self, from: Vec3f, axis: Vec3f, n: f32, share: impl Fn(Option<&Hit>) -> f32) -> f32 {
        const GOLDEN_ANGLE: f32 = 2.399_963;
        let side = if axis.y.abs() < 0.9 { vec3f(0.0, 1.0, 0.0) } else { vec3f(1.0, 0.0, 0.0) };
        let s1 = Vec3f::cross(axis, side).normalize();
        let s2 = Vec3f::cross(axis, s1);
        let mut sum = 0.0;
        for i in 0..LOBE_WAYS {
            // (cos^n over the hemisphere: the share within angle a is 1 - cos(a)^(n + 1))
            let u = (1.0 - (i as f32 + 0.5) / LOBE_WAYS as f32).powf(1.0 / (n + 1.0));
            let (s, c) = (i as f32 * GOLDEN_ANGLE).sin_cos();
            let r = (1.0 - u * u).max(0.0).sqrt();
            let d = (axis * u + s1 * (r * c) + s2 * (r * s)).normalize();
            sum += share(self.cast_built(from, d, 0.0).as_ref());
        }
        sum / LOBE_WAYS as f32
    }

    /// What of a light's pool's light (`pool_of`) its form factor delivers to the room (`facing`): a way to a
    /// surface `D` off takes D^2 / (D^2 + near) of a point's (its near term, a disc as wide as the pool, keeps the
    /// rest from it: much of a wide pool's near a wall), a way out through an opening all of it (it leaves).
    fn pool_delivers(&self, pool: &RoomLight) -> f32 {
        self.lobe_share(pool.pos, pool.normal, 1.0, |hit| match hit {
            Some(hit) if !(hit.open && hit.plane != Some(FLOOR)) => {
                let d2 = hit.t * hit.t;
                d2 / (d2 + pool.near)
            }
            _ => 1.0,
        })
    }

    /// What of a light in a cone (`RoomLight::cone`) that sends its axis out of the room falls inside: the share of
    /// its beam (cos^(k + 1) with its face's cosine) that meets the room's closed surfaces; all of it where the light
    /// stands outside the room's shell.
    fn cone_stays(&self, l: &RoomLight) -> f32 {
        if self.cast_built(l.pos, l.normal, 0.0).is_none() {
            return 1.0;
        }
        self.lobe_share(l.pos, l.normal, l.cone + 1.0, |hit| match hit {
            Some(hit) if !(hit.open && hit.plane != Some(FLOOR)) => 1.0,
            _ => 0.0,
        })
    }

    /// Puts the lights in: their places, beams and intensities, the bounce
    /// they and the daylight (`with_daylight`, first) give the room, and a
    /// stand or a drop pipe under or over each of `stands`. A light standing
    /// as pieces has one stand, so the stands are not in step with `lights`.
    /// A light in a cone also lays its pool's first bounce (`pool_of`) as a
    /// light of its own after them.
    pub fn with_lights(mut self, lights: Vec<RoomLight>, stands: &[Stand]) -> Room {
        // The bounce: each light puts out pi I0 (a Lambertian face; a light in a
        // cone less, and its pool's first bounce lit as a light, below), which
        // the room's mean albedo hands round its whole area until it is absorbed.
        // An open wall reflects nothing; a floor on the ground bounces the ground's mean.
        let size = self.max - self.min;
        // (an arched room: the vault's strip, the side walls up to the springings, the ends its section)
        let (floor_area, ceiling_area, wall_areas) = match &self.arch {
            Some(arch) => (size.x * size.z, arch.length() * size.z, [arch.wall * size.z, arch.wall * size.z, arch.area(), arch.area()]),
            None => (size.x * size.z, size.x * size.z, [size.y * size.z, size.y * size.z, size.y * size.x, size.y * size.x]),
        };
        let wall_area: f32 = wall_areas.iter().sum();
        let openings = self.openings();
        // (a styled window or a door is open only where its glass is; a plain one counts whole, as it always has)
        let open_walls = openings.len() - self.real.len();
        let pass: Vec<f32> = (0..openings.len()).map(|i| if i < open_walls { 1.0 } else { self.real[i - open_walls].styled.as_ref().map_or(1.0, |s| s.share) }).collect();
        // (the walls' openings: an open ceiling takes its own area out of the ceiling's, which reflects nothing then)
        let open_area: f32 = openings.iter().zip(&pass).filter(|(o, _)| o.normal.y == 0.0).map(|(o, pass)| o.area() * pass).sum();
        let closed_wall = (wall_area - open_area).max(0.0);
        let area = floor_area + wall_area + ceiling_area;
        let floor_mean = self.floor_ground().map_or(self.floor, |g| g.mean);
        let closed_ceiling = if self.open[CEILING] { 0.0 } else { ceiling_area };
        let mean = (floor_mean * floor_area + self.wall * closed_wall + self.ceiling * closed_ceiling) / area;
        let mut lights = lights;
        let mut put_out = Vec3f::default();
        // (the light the pools' near terms keep from the room, spread round it as it falls: irradiance times the area)
        let mut pools_spread = Vec3f::default();
        let mut pools = Vec::new();
        for l in &lights {
            // (under an open ceiling the pool law below does not hold: a roof's floodlight stands at its edge and throws
            // its broad beam along the deck and out over the parapet, so no pool gathers where its axis meets the floor,
            // and that pool's first bounce, laid there as a light facing up, lit only the plant and the huts. A roof
            // keeps the bounce its looks were set and judged by: each light a face over the room's whole area, as before
            // the pools came)
            if !(l.cone > 0.0) || self.open[CEILING] {
                // a face puts out pi times its intensity along its normal, a flame 4 pi times its intensity
                put_out += l.intensity * (if l.omni { 4.0 } else { 1.0 } * std::f32::consts::PI);
                continue;
            }
            // A light in a cone (its face's cosine times cos^k off its axis) puts out 2 / (k + 2) of a Lambertian
            // face's light, and nearly all of it falls in a pool where its axis meets the room: that pool sends its
            // first bounce back as a Lambertian face of the surface's albedo there, so what faces it (a hangar's vault
            // over its high-bays) is lit and what does not (the walls' feet between the pools) falls into the dark,
            // and only the light the pool sends on is spread round the room. The pool's near term (as wide as the
            // cone's half power) keeps a share of its light from what stands near it (`pool_delivers`): that share is
            // spread round the room with the rest, so the pool's whole first bounce arrives. A light whose axis leaves
            // the room (an opening, a window) puts in only the share of its beam that meets the room (`cone_stays`).
            let flux = l.intensity * (std::f32::consts::PI * 2.0 / (l.cone + 2.0));
            match self.pool_of(l) {
                Some((pool, albedo)) if self.bounce > 0.0 => {
                    let first = mul(flux, albedo);
                    put_out += first;
                    pools_spread += first * (1.0 - self.pool_delivers(&pool));
                    pools.push(RoomLight { intensity: first * (self.bounce * std::f32::consts::FRAC_1_PI), ..pool });
                }
                Some(_) => put_out += flux,
                None => put_out += flux * self.cone_stays(l),
            }
        }
        lights.extend(pools);
        // An opening puts in pi times its radiance over its area, as a Lambertian face filling it does.
        for (opening, radiance) in &self.windows {
            put_out += *radiance
                * match opening.arch {
                    Some(_) => std::f32::consts::PI * opening.area(),
                    None => std::f32::consts::PI * 4.0 * opening.half.x * opening.half.y,
                };
        }
        // A disc outside puts in its irradiance over each opening it shines in through, as the opening faces it.
        for sun in &self.daylight {
            for (opening, pass) in openings.iter().zip(&pass) {
                put_out += sun.irradiance * (opening.area() * (-opening.normal.dot(sun.dir)).max(0.0) * pass);
            }
        }
        let keep = |a: f32| a.min(0.95) / (1.0 - a.min(0.95));
        self.ambient = (mul(put_out, vec3f(keep(mean.x), keep(mean.y), keep(mean.z))) + pools_spread) * (self.bounce / area);
        for &Stand { at: p, half_height, by_bottom, modelled } in stands {
            let bottom = p.y - half_height;
            let top = p.y + half_height;
            let high = bottom - self.min.y > HANG_SHARE * size.y;
            // (under a vault, from its soffit straight over the light; under an open ceiling nothing hangs: a light
            // up there stands on its pole)
            let roof = self.roof_y(p.x);
            let hangs = !self.open[CEILING] && (high || (!by_bottom && top > roof - HANG_GAP));
            if hangs {
                if top < roof {
                    self.rods.push(Rod::new(vec3f(p.x, roof, p.z), vec3f(p.x, top, p.z), PIPE_RADIUS));
                }
                continue;
            }
            if bottom <= self.min.y + 0.05 {
                continue;
            }
            let foot = vec3f(p.x, self.min.y, p.z);
            // (on a roof a light standing that high is a floodlight on its mast)
            if self.open[CEILING] && bottom - self.min.y > MAST_FROM_M {
                self.rods.push(Rod { albedo: MAST_ALBEDO, ..Rod::new(foot, vec3f(p.x, bottom, p.z), MAST_RADIUS) });
                continue;
            }
            // (a light whose model stands on a stand of its own)
            if modelled {
                continue;
            }
            self.rods.push(Rod::new(foot, vec3f(p.x, bottom, p.z), POLE_RADIUS));
            // Three legs from the pole, turned to the light's own bearing.
            let knee = vec3f(p.x, self.min.y + LEG_TOP.min(0.6 * (bottom - self.min.y)), p.z);
            let bearing = p.x.atan2(p.z);
            for k in 0..3 {
                let a = bearing + (k as f32) * std::f32::consts::TAU / 3.0 + 0.5;
                self.rods.push(Rod::new(knee, foot + vec3f(a.sin(), 0.0, a.cos()) * LEG_SPREAD, LEG_RADIUS));
            }
        }
        (self.smooth, self.shaped) = (0..lights.len()).partition(|&i| !lights[i].shaped_beam);
        self.lights = lights;
        self
    }

    /// Whether `stand` stands on the room's floor (`with_lights` gives it a tripod, or leaves it to its model): it
    /// neither hangs from the ceiling, nor stands on a roof's mast, nor sits on the floor itself.
    pub fn stands_on_floor(&self, stand: &Stand) -> bool {
        let size = self.max - self.min;
        let p = stand.at;
        let (bottom, top) = (p.y - stand.half_height, p.y + stand.half_height);
        let high = bottom - self.min.y > HANG_SHARE * size.y;
        let hangs = !self.open[CEILING] && (high || (!stand.by_bottom && top > self.roof_y(p.x) - HANG_GAP));
        !hangs && bottom > self.min.y + 0.05 && !(self.open[CEILING] && bottom - self.min.y > MAST_FROM_M)
    }

    /// The floor's height in the map's frame (metres from the camera, negative).
    pub fn floor_y(&self) -> f32 {
        self.min.y
    }

    /// Puts the light fittings' bodies in (pattern.rs `housings`), one list
    /// per light with whether nothing else holds that light (no stand),
    /// drawn over the room as the stands are, in that order. A body of such a
    /// light that hangs free under the ceiling (clear of every closed wall,
    /// with a gap above it) hangs from two wires near its ends, up to the
    /// ceiling or the beam over it.
    pub fn with_housings(mut self, housings: Vec<(Vec<Housing>, bool)>) -> Room {
        let groups: Vec<HousingGroup> = housings
            .into_iter()
            .filter_map(|(list, free)| HousingGroup::new(list.iter().enumerate().map(|(i, h)| (*h, if free { self.wires_of(i, &list) } else { None })).collect()))
            .collect();
        self.housings = groups;
        self.services = self.lay_services();
        self
    }

    /// A parking deck's service pipes (`Services`), laid round what hangs under its slab: the two mains along the deck
    /// just under the beams across it, one pair over the middle aisle (from AISLE_SERVICES east of its middle, short of
    /// the first rib east) and one west of the first rib west of the middle (short of the next rib or the west wall),
    /// each in the first slot out that no column, rod, fitting, sign or wire stands in along its whole length; a
    /// sprinkler branch east from the main in each bay between the beams, 1.5 m from the beam on its south side or the
    /// nearest place to that clear of the fittings; hangers every HANGER_STEP along the mains (the first half a step
    /// past the first beam's line) and BRANCH_HANGER_STEP along the branches, up to the slab or the soffit over them,
    /// and a head under each branch midway between its hangers. The mains and the branches run to an open side's edge
    /// and stop short of a closed wall. None where the room is no deck with its level painted, its ceiling is open (no
    /// slab), it has no beams, or no slot is clear (said once in the log).
    fn lay_services(&self) -> Option<Services> {
        let (mid, _, _) = self.stalls?;
        if self.open[CEILING] {
            return None;
        }
        let beams: Vec<&Part> = self.parts.iter().filter(|p| p.kind == PartKind::Beam).collect();
        let across: Vec<&Part> = beams.iter().copied().filter(|p| p.hi.x - p.lo.x > p.hi.z - p.lo.z).collect();
        let along: Vec<&Part> = beams.iter().copied().filter(|p| p.hi.z - p.lo.z > p.hi.x - p.lo.x).collect();
        // the ribs east of the middle, nearest first, and west of it, nearest first
        let mut east: Vec<&Part> = along.iter().copied().filter(|p| p.lo.x > mid.x).collect();
        east.sort_by(|a, b| a.lo.x.total_cmp(&b.lo.x));
        let mut west: Vec<&Part> = along.iter().copied().filter(|p| p.hi.x < mid.x).collect();
        west.sort_by(|a, b| b.hi.x.total_cmp(&a.hi.x));
        let soffit = across.iter().map(|p| p.lo.y).fold(f32::INFINITY, f32::min);
        if !soffit.is_finite() {
            return None;
        }
        let said = || {
            static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if !SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
                log!("hdri room: a parking deck's service pipes find no clear slot under its slab; it is drawn without them");
            }
        };
        // what stands or hangs under the slab, as boxes (least corner, greatest): the columns, the stands' rods, the
        // fittings' and the signs' bodies, their wires
        let mut obstacles: Vec<(Vec3f, Vec3f)> = self.parts.iter().filter(|p| p.kind == PartKind::Column).map(|p| (p.lo, p.hi)).collect();
        for rod in &self.rods {
            let r = Vec3f::all(rod.radius);
            obstacles.push((vec3f(rod.a.x.min(rod.b.x), rod.a.y.min(rod.b.y), rod.a.z.min(rod.b.z)) - r, vec3f(rod.a.x.max(rod.b.x), rod.a.y.max(rod.b.y), rod.a.z.max(rod.b.z)) + r));
        }
        for group in &self.housings {
            for (h, _, _, wires) in &group.housings {
                let half = [h.half.x, h.half.y, h.half.z];
                let reach = |a: Vec3f| (0..3).map(|i| h.axes[i].dot(a).abs() * half[i]).sum::<f32>();
                let r = vec3f(reach(vec3f(1.0, 0.0, 0.0)), reach(vec3f(0.0, 1.0, 0.0)), reach(vec3f(0.0, 0.0, 1.0)));
                obstacles.push((h.centre - r, h.centre + r));
                for wire in wires.iter().flatten() {
                    let r = Vec3f::all(wire.radius);
                    let lo = vec3f(wire.a.x.min(wire.b.x), wire.a.y.min(wire.b.y), wire.a.z.min(wire.b.z));
                    let hi = vec3f(wire.a.x.max(wire.b.x), wire.a.y.max(wire.b.y), wire.a.z.max(wire.b.z));
                    obstacles.push((lo - r, hi + r));
                }
            }
        }
        let clear = |lo: Vec3f, hi: Vec3f| obstacles.iter().all(|(a, b)| a.x >= hi.x || b.x <= lo.x || a.y >= hi.y || b.y <= lo.y || a.z >= hi.z || b.z <= lo.z);
        // both mains on the brackets' struts, their bottoms on the strut's top
        let y_strut = soffit - TRAPEZE_DROP;
        let (y_drain, y_main) = (y_strut + BRACKET_STRUT_RADIUS + DRAIN_RADIUS, y_strut + BRACKET_STRUT_RADIUS + SPRINKLER_RADIUS);
        let low = y_strut - BRACKET_STRUT_RADIUS - SERVICE_GAP;
        // (a main's slot need only be clear from under the struts to over the drain: the fittings over them and their
        // wires leave it, the brackets' rods stand between the rows)
        let high = y_drain + DRAIN_RADIUS + SERVICE_GAP;
        // (to an open side's edge; short of a closed wall)
        let inset = |k: usize| if self.open[k] { 0.0 } else { 0.3 };
        let (z0, z1) = (self.min.z + inset(NORTH), self.max.z - inset(SOUTH));
        let branch_low = y_main - BRANCH_RADIUS - HEAD_LENGTH - SERVICE_GAP;
        // a rod's top: the slab, or the soffit of what spans over the point above the rod's foot `y0`
        let top = |x: f32, z: f32, y0: f32| {
            self.parts.iter().filter(|p| p.lo.y > y0 && p.lo.x <= x && x <= p.hi.x && p.lo.z <= z && z <= p.hi.z).map(|p| p.lo.y).fold(self.max.y, f32::min)
        };
        let row = |along_z: bool, across: f32, start: f32, step: f32, end: f32, y0: f32, radius: f32, albedo: Vec3f, tip: Option<f32>| {
            let n = ((end - start) / step).floor().max(0.0) as usize + 1;
            let tops = (0..n)
                .map(|k| {
                    let a = start + k as f32 * step;
                    tip.unwrap_or_else(|| if along_z { top(across, a, y0) } else { top(a, across, y0) })
                })
                .collect();
            Ticks { along_z, across, start, step, y0, tops, radius, albedo }
        };
        let mut lines: Vec<f32> = across.iter().map(|p| 0.5 * (p.lo.z + p.hi.z)).collect();
        lines.sort_by(f32::total_cmp);
        let first = lines.first().copied().unwrap_or(z0);
        let from = first - ((first - z0) / HANGER_STEP).floor() * HANGER_STEP + 0.5 * HANGER_STEP;
        let from = if from - HANGER_STEP >= z0 { from - HANGER_STEP } else { from };
        let count = ((z1 - from) / HANGER_STEP).floor().max(0.0) as usize + 1;
        let hanger = Vec3f::all(HANGER_ALBEDO);
        let bay = lines.windows(2).map(|w| w[1] - w[0]).fold(f32::INFINITY, f32::min);
        let mut services = Services { lo: Vec3f::all(f32::INFINITY), hi: Vec3f::all(f32::NEG_INFINITY), mains: Vec::new(), rods: Vec::new(), struts: Vec::new(), branches: Vec::new() };
        // Each side of the middle (east `s` 1, west -1): the drain nearest the middle (east over the aisle, west beside
        // the nearest rib), the sprinkler main further out, each in the first slot out from the last that is clear its
        // whole length, short of the next rib; the brackets under both; the sprinkler's branches out to that side's wall.
        for (s, ribs) in [(1.0f32, &east), (-1.0, &west)] {
            let Some(rib) = ribs.first() else { continue };
            let x_end = if s > 0.0 { self.max.x - inset(EAST) } else { self.min.x + inset(WEST) };
            // (east, the pair runs over the aisle the eye stands in, from AISLE_SERVICES off its middle and short of the
            // first rib, as the parking_garage photographs have their red main and drain over the driving aisle; west,
            // beside the first rib and short of the next)
            let over_aisle = s > 0.0;
            let bound = if over_aisle { rib.lo.x } else { ribs.get(1).map_or(x_end, |next| next.hi.x.max(x_end)) };
            // (the slot's middle for a pipe of `radius` from `from` outward, its whole width clear)
            let slot = |from: f32, radius: f32| {
                let width = 2.0 * (radius + SERVICE_GAP);
                (0..)
                    .map(|i| from + s * 0.01 * i as f32)
                    .take_while(|&x| (x + s * width - bound) * s <= 0.0)
                    .find(|&x| {
                        let (a, b) = (x.min(x + s * width), x.max(x + s * width));
                        clear(vec3f(a, low, z0), vec3f(b, high, z1))
                    })
                    .map(|x| x + s * (SERVICE_GAP + radius))
            };
            let edge = if over_aisle { mid.x + AISLE_SERVICES } else { rib.lo.x };
            let Some(x_drain) = slot(edge, DRAIN_RADIUS) else {
                said();
                continue;
            };
            let Some(x_main) = slot(x_drain + s * DRAIN_RADIUS, SPRINKLER_RADIUS) else {
                said();
                continue;
            };
            services.mains.push(Run { along_z: true, across: x_drain, y: y_drain, from: z0, to: z1, radius: DRAIN_RADIUS, albedo: DRAIN_ALBEDO });
            services.mains.push(Run { along_z: true, across: x_main, y: y_main, from: z0, to: z1, radius: SPRINKLER_RADIUS, albedo: SPRINKLER_ALBEDO });
            // the brackets: a strut across under both mains at each hanger place, a rod up from each of its ends
            let (s0, s1) = (x_drain - s * (DRAIN_RADIUS + STRUT_REACH), x_main + s * (SPRINKLER_RADIUS + STRUT_REACH));
            let (s0, s1) = (s0.min(s1), s0.max(s1));
            services.struts.push(Struts { from: s0, to: s1, y: y_strut, start: from, step: HANGER_STEP, count, radius: BRACKET_STRUT_RADIUS });
            services.rods.extend([s0 + 0.5 * STRUT_REACH, s1 - 0.5 * STRUT_REACH].map(|x| row(true, x, from, HANGER_STEP, z1, y_strut, HANGER_RADIUS, hanger, None)));
            let (b0, b1) = (x_main.min(x_end), x_main.max(x_end));
            if bay.is_finite() {
                for &line in &lines {
                    // the branch in the bay south of the beam: 1.5 m off it, or the nearest clear place to that
                    let z = (0..300).map(|i| line + 1.5 + 0.01 * (if i % 2 == 0 { i / 2 } else { -(i + 1) / 2 }) as f32).find(|&z| {
                        z + BRANCH_RADIUS < z1.min(line + 0.5 * bay)
                            && z - BRANCH_RADIUS > line + 0.5
                            && clear(vec3f(b0, branch_low, z - BRANCH_RADIUS - SERVICE_GAP), vec3f(b1, self.max.y, z + BRANCH_RADIUS + SERVICE_GAP))
                    });
                    let Some(z) = z else {
                        static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
                        if !SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
                            log!("hdri room: a parking deck's bay at z {line:.2} m has no clear place for its sprinkler branch; it has none");
                        }
                        continue;
                    };
                    let tip = y_main - BRANCH_RADIUS;
                    // (its hangers and heads counted from the main outward)
                    let (h0, k0) = if s > 0.0 { (x_main + 0.5 * BRANCH_HANGER_STEP, x_main + BRANCH_HANGER_STEP) } else {
                        let n = |off: f32| ((x_main - off - x_end) / BRANCH_HANGER_STEP).floor().max(0.0);
                        (x_main - 0.5 * BRANCH_HANGER_STEP - n(0.5 * BRANCH_HANGER_STEP) * BRANCH_HANGER_STEP, x_main - BRANCH_HANGER_STEP - n(BRANCH_HANGER_STEP) * BRANCH_HANGER_STEP)
                    };
                    let (h1, k1) = if s > 0.0 { (x_end, x_end) } else { (x_main - 0.5 * BRANCH_HANGER_STEP, x_main - BRANCH_HANGER_STEP) };
                    services.branches.push((
                        Run { along_z: false, across: z, y: y_main, from: b0, to: b1, radius: BRANCH_RADIUS, albedo: SPRINKLER_ALBEDO },
                        row(false, z, h0, BRANCH_HANGER_STEP, h1, y_main + BRANCH_RADIUS, HANGER_RADIUS, hanger, None),
                        row(false, z, k0, BRANCH_HANGER_STEP, k1, tip - HEAD_LENGTH, HEAD_RADIUS, HEAD_ALBEDO, Some(tip)),
                    ));
                }
            }
            services.lo = vec3f(services.lo.x.min(s0).min(b0), (y_strut - BRACKET_STRUT_RADIUS).min(y_main - BRANCH_RADIUS - HEAD_LENGTH), z0);
            services.hi = vec3f(services.hi.x.max(s1).max(b1), self.max.y, z1);
        }
        if services.mains.is_empty() {
            return None;
        }
        Some(services)
    }

    /// The two wires the free body `own[i]` hangs from, or None where it is
    /// fixed to a wall, stands on the floor or sits on what is above it. Each
    /// wire's foot lies on the body's top straight over a point WIRE_INSET in
    /// from an end along its length (its first axis, or its second where the
    /// first stands upright); it runs straight up to the ceiling, a part's
    /// soffit or the next body of its own light above it (a stack of tubes
    /// hangs one from the other, its top one from the ceiling).
    fn wires_of(&self, i: usize, own: &[Housing]) -> Option<[Rod; 2]> {
        let h = &own[i];
        let half = [h.half.x, h.half.y, h.half.z];
        // the body's extent in the room's own axes
        let reach = |a: Vec3f| (0..3).map(|i| h.axes[i].dot(a).abs() * half[i]).sum::<f32>();
        let (rx, ry, rz) = (reach(vec3f(1.0, 0.0, 0.0)), reach(vec3f(0.0, 1.0, 0.0)), reach(vec3f(0.0, 0.0, 1.0)));
        if h.centre.y - ry - self.min.y < WIRE_GAP {
            return None;
        }
        let clear = [
            (WEST, h.centre.x - rx - self.min.x),
            (EAST, self.max.x - h.centre.x - rx),
            (NORTH, h.centre.z - rz - self.min.z),
            (SOUTH, self.max.z - h.centre.z - rz),
        ];
        if clear.iter().any(|&(k, gap)| !self.open[k] && gap < WIRE_WALL_CLEAR) {
            return None;
        }
        let up = vec3f(0.0, 1.0, 0.0);
        let k = if h.axes[0].y.abs() > 0.7 { 1 } else { 0 };
        let inset = WIRE_INSET.min(WIRE_INSET_SHARE * half[k]);
        let wire = |s: f32| -> Option<Rod> {
            // (a dome hangs on one drop pipe from its top)
            let p = if h.dome { h.centre } else { h.centre + h.axes[k] * (s * (half[k] - inset)) };
            // up from p to where it leaves the box: the nearest of its slabs' sides above
            let leave = (0..3)
                .filter_map(|i| {
                    let v = h.axes[i].y;
                    (v.abs() > 1.0e-6).then(|| (half[i] * v.signum() - (p - h.centre).dot(h.axes[i])) / v)
                })
                .fold(f32::INFINITY, f32::min);
            let foot = p + up * leave.max(0.0);
            let ceiling = if self.open[CEILING] { f32::INFINITY } else { self.roof_y(foot.x) - foot.y };
            // (a dome under a rib hangs from the rib's inner chord)
            let ceiling = match (h.dome, &self.steel, &self.arch) {
                (true, Some(steel), Some(arch)) => steel.rib_over(arch, self.across(foot).x, foot.z).map_or(ceiling, |y| ceiling.min(self.min.y + y - foot.y)),
                _ => ceiling,
            };
            let above = self.cast_parts(foot, up, ceiling).map_or(ceiling, |(t, _, _)| t);
            let above = own.iter().enumerate().filter(|&(j, _)| j != i).filter_map(|(_, other)| rise_to_box(foot, other)).fold(above, f32::min);
            (above.is_finite() && above > WIRE_GAP).then(|| Rod::new(foot, foot + up * above, if h.dome { DROP_PIPE_RADIUS } else { WIRE_RADIUS }))
        };
        if h.dome {
            // (the pipe, and no second wire: a rod of no length is never seen)
            let pipe = wire(0.0)?;
            return Some([pipe, Rod::new(pipe.a, pipe.a, 0.0)]);
        }
        Some([wire(-1.0)?, wire(1.0)?])
    }

    /// Lays each plane's grid of the smooth lights' irradiance (rows spread
    /// by `run`). The same grids whatever the map's width, so every lookup
    /// (a bake at any size, the keyless copy, the key) reads the same room.
    /// A grid takes at most GRID_NODES_MAX nodes: the lights nearest the
    /// plane are left out of it (`PlaneGrid::apart`, summed per lookup there)
    /// until the rest fit. A plane whose rows the runner skipped keeps none
    /// and sums its lights per lookup. Cost per bake: each node the sum of
    /// the smooth lights that light the plane, at most GRID_NODES_MAX x those
    /// lights a plane; each cell a sign test per light whose cut crosses it.
    pub fn with_grids(mut self, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Room {
        // (plane, step, nodes across and up, the lights in its grid, those apart, the lights whose cut crosses it)
        let mut plans = Vec::new();
        // (an arched room: the vault in place of the ceiling, which no ray meets)
        let planes = (FLOOR..=SOUTH).filter(|&k| !(self.arch.is_some() && k == CEILING)).chain(self.arch.is_some().then_some(VAULT));
        for k in planes {
            if k != VAULT && self.open[k] {
                continue;
            }
            let ((u0, u1), (v0, v1)) = self.plane_range(k);
            let normal = plane_normal(k);
            // (the vault's: points round its arc at both ends, each with its own normal, stand for its corners)
            let corners: Vec<Vec3f> = match &self.arch {
                Some(arch) if k == VAULT => (0..18).map(|i| self.plane_point(k, if i < 9 { u0 } else { u1 }, arch.length() * (i % 9) as f32 / 8.0)).collect(),
                _ => [(u0, v0), (u1, v0), (u0, v1), (u1, v1)].map(|(u, v)| self.plane_point(k, u, v)).to_vec(),
            };
            // The lights that light the plane at all (in front of it, and
            // facing some of it: its front half-space holds a corner), nearest
            // first, by how far each is from the part of the plane it lights:
            // the plane under it when it faces the plane, else where its own
            // plane crosses this one, further off the more the two lie alike.
            // The others give it nothing. (The vault's under a light is the
            // arc's point straight out from its centre through the light.)
            let mut lighting: Vec<(f32, usize)> = self
                .smooth
                .iter()
                .copied()
                .filter(|&i| corners.iter().any(|c| self.lights[i].fronts(*c)))
                .filter_map(|i| {
                    let l = &self.lights[i];
                    let (d, normal) = match &self.arch {
                        Some(arch) if k == VAULT => {
                            let q = self.across(l.pos);
                            let n = arch.normal_at(q);
                            (arch.under(q), vec3f(n.x, n.y, 0.0))
                        }
                        _ => ((l.pos - corners[0]).dot(normal), normal),
                    };
                    let lit = if l.omni || l.normal.dot(normal) < 0.0 { d } else { d / Vec3f::cross(l.normal, normal).length().max(1.0e-6) };
                    (d > 0.0).then(|| (lit.max(l.near.sqrt()).max(GRID_NEAR_M), i))
                })
                .collect();
            lighting.sort_by(|a, b| a.0.total_cmp(&b.0));
            // The grid's spacing follows the nearest light in it; a light so
            // near that the grid would take more than GRID_NODES_MAX nodes
            // stands apart, and so on until the nearest left fits.
            let span = (u1 - u0).max(v1 - v0);
            let nodes = |step: f32| (((u1 - u0) / step).ceil() as usize + 1).saturating_mul(((v1 - v0) / step).ceil() as usize + 1);
            let first = lighting.iter().position(|&(near, _)| nodes(GRID_SHARE * near) <= GRID_NODES_MAX).unwrap_or(lighting.len());
            if first > 0 {
                static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
                if !SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
                    log!(
                        "hdri room: {first} light(s) stand within {:.3} m of plane {k}, too near for a grid of {GRID_NODES_MAX} nodes; it sums them per texel",
                        lighting[first - 1].0
                    );
                }
            }
            let step = lighting.get(first).map_or(span, |&(near, _)| GRID_SHARE * near);
            // (the ground's street lamps come in through the mouths and fall off and cut along the plane: a plane no
            // light of the room's own makes fine still takes them on a grid as fine as the room's height asks)
            let lamps = self.ground.as_ref().is_some_and(|g| g.lamps.is_some());
            let step = if lamps { step.min(GRID_SHARE * (self.max.y - self.min.y)) } else { step };
            // (the vault's normal turns along v: its grid follows that too, where its nodes allow)
            let step = match &self.arch {
                Some(arch) if k == VAULT && nodes(step.min(VAULT_TURN_STEP * arch.radius)) <= GRID_NODES_MAX => step.min(VAULT_TURN_STEP * arch.radius),
                _ => step,
            };
            let nu =(((u1 - u0) / step).ceil() as usize + 1).max(2);
            let nv = (((v1 - v0) / step).ceil() as usize + 1).max(2);
            let step = ((u1 - u0) / (nu - 1) as f32).max((v1 - v0) / (nv - 1) as f32).max(1.0e-6);
            let apart: Vec<u32> = lighting[..first].iter().map(|&(_, i)| i as u32).collect();
            // In the studio's order, as the sum per lookup takes them.
            let mut inside: Vec<usize> = lighting[first..].iter().map(|&(_, i)| i).collect();
            inside.sort_unstable();
            // The lights whose cut crosses the plane: it has corners on both sides of their face's plane.
            let crossing: Vec<u32> = inside
                .iter()
                .copied()
                .filter(|&i| {
                    let l = &self.lights[i];
                    let front = corners.iter().filter(|c| l.fronts(**c)).count();
                    front < corners.len()
                })
                .map(|i| i as u32)
                .collect();
            plans.push((k, step, nu, nv, inside, apart, crossing));
        }
        for (k, step, nu, nv, inside, apart, crossing) in plans {
            let ((u0, _), (v0, _)) = self.plane_range(k);
            let normal = plane_normal(k);
            let node = |i: usize, j: usize| self.plane_point(k, u0 + i as f32 * step, v0 + j as f32 * step);
            // (the vault's normal is a row's: its v)
            let row_normal = |j: usize| if k == VAULT { self.vault_normal(v0 + j as f32 * step) } else { normal };
            // Row j: its nodes, and the cells above it with the lights whose cut crosses each (their corners on both sides).
            let rows: Vec<std::sync::Mutex<(Vec<Vec3f>, Vec<Vec<u32>>)>> = (0..nv).map(|_| std::sync::Mutex::new((Vec::new(), Vec::new()))).collect();
            run(nv, &|j| {
                // (and the ground's lamps outside, whose light lies as smooth on the plane: `lamps_in`)
                let lamps = self.ground.as_ref().and_then(|g| g.lamps.as_deref());
                let normal = row_normal(j);
                let values: Vec<Vec3f> = (0..nu)
                    .map(|i| {
                        let x = node(i, j);
                        let e = inside.iter().fold(Vec3f::default(), |e, &l| e + light_on(&self.lights[l], x, normal));
                        match lamps {
                            Some(lamps) => e + self.lamps_in(lamps, x, normal, None),
                            None => e,
                        }
                    })
                    .collect();
                let mut cells: Vec<Vec<u32>> = Vec::new();
                if j + 1 < nv && !crossing.is_empty() {
                    cells = vec![Vec::new(); nu - 1];
                    for &l in &crossing {
                        let light = &self.lights[l as usize];
                        let side = |i: usize, j: usize| light.normal.dot(node(i, j) - light.pos);
                        // The side is linear along the row: only the cells near where it is 0 can hold the cut.
                        let (at, along) = (side(0, j), side(1, j) - side(0, j));
                        let up = side(0, j + 1) - at;
                        let (first, last) = if along.abs() > 1.0e-12 {
                            let (a, b) = ((-at) / along, (-at - up) / along);
                            ((a.min(b).floor() - 2.0).max(0.0), (a.max(b).ceil() + 2.0).min((nu - 2) as f32))
                        } else {
                            (0.0, (nu - 2) as f32)
                        };
                        if !(first <= last) {
                            continue;
                        }
                        for i in first as usize..=last as usize {
                            let sides = [side(i, j) > 0.0, side(i + 1, j) > 0.0, side(i, j + 1) > 0.0, side(i + 1, j + 1) > 0.0];
                            if sides.contains(&true) && sides.contains(&false) {
                                cells[i].push(l);
                            }
                        }
                    }
                }
                *rows[j].lock().unwrap() = (values, cells);
            });
            let rows: Vec<(Vec<Vec3f>, Vec<Vec<u32>>)> = rows.into_iter().map(|row| row.into_inner().unwrap()).collect();
            if rows.iter().any(|row| row.0.len() != nu) {
                continue;
            }
            let values: Vec<Vec3f> = rows.iter().flat_map(|row| row.0.iter().copied()).collect();
            let (mut kink_start, mut kinked) = (Vec::new(), Vec::new());
            if rows.iter().any(|row| row.1.iter().any(|cell| !cell.is_empty())) {
                kink_start.reserve((nu - 1) * (nv - 1) + 1);
                for row in rows.iter().take(nv - 1) {
                    for cell in &row.1 {
                        kink_start.push(kinked.len() as u32);
                        kinked.extend(cell);
                    }
                }
                kink_start.push(kinked.len() as u32);
            }
            self.grids[k] = Some(PlaneGrid { u0, v0, step, nu, nv, values, apart, kink_start, kinked });
        }
        self
    }

    /// Lights the mirror for a map whose texel is `texel` radians (the
    /// narrowest footprint its lookups filter over, `radiance`):
    /// `light(k, d, foot)` is entry `k` of `proxies` alone over black along
    /// `d`, drawn for a footprint `foot` radians wide, and `proxies` are
    /// where each of those lights stands. Each layer's lobes on the floor
    /// (`mirror_lobes`) set its equirect's texel (half the narrowest, no finer
    /// than two of the map's texels, MIRROR_LAYER_MIN..=MIRROR_LAYER_MAX
    /// wide), and only a light some lobe is wider than a texel of gets one,
    /// its rows spread by `run`; past MIRROR_LAYERS_MAX such lights, those
    /// standing nearest one another share one (`mirror_groups`, summed, as
    /// fine as its finest member wants). A light whose equirect draws
    /// nothing is dropped. With an open wall, `sky(d)` (the outside, as
    /// `radiance` takes it) is tabled for a rough floor's mirror of it
    /// (`outside_mirrored`). Without gloss on the floor or its road there is
    /// no mirror.
    pub fn with_mirror(
        mut self,
        proxies: Vec<MirrorProxy>,
        texel: f32,
        light: &(dyn Fn(usize, Vec3f, f32) -> Vec3f + Sync),
        support: &(dyn Fn(usize) -> Option<(Vec3f, f32)> + Sync),
        sky: &(dyn Fn(Vec3f) -> Vec3f + Sync),
        run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)),
    ) -> Room {
        self.texel = texel;
        // (the ground always mirrors a little: its asphalt's and its grass's sheen, a lake's water; so do puddles)
        let glossy = self.gloss > 0.0 || self.floor_ground().is_some() || self.puddles > 0.0;
        if !glossy {
            return self;
        }
        if !self.mouths.is_empty() {
            // The outside's table, half a turn of padding each side.
            let wide = self.outside_w();
            let (w, h, pad) = (wide, wide / 2, wide / 2);
            let rows: Vec<std::sync::Mutex<Vec<Vec3f>>> = (0..h).map(|_| std::sync::Mutex::new(Vec::new())).collect();
            let open_sky = self.open[CEILING];
            run(h, &|y| {
                let at = |x: usize| {
                    let u = (x as f32 - pad as f32 + 0.5) / w as f32;
                    let d = equirect_uv_to_dir([u.rem_euclid(1.0), (y as f32 + 0.5) / h as f32]);
                    sky(self.off_discs(vec3f(d[0], d[1], d[2])))
                };
                let row = if open_sky {
                    // (the turn once, its padding copied from it: under the open sky the table is the widest)
                    let turn: Vec<Vec3f> = (pad..pad + w).map(at).collect();
                    (0..w + 2 * pad).map(|x| turn[(x + w - pad) % w]).collect()
                } else {
                    (0..w + 2 * pad).map(at).collect()
                };
                *rows[y].lock().unwrap() = row;
            });
            let rows: Vec<Vec<Vec3f>> = rows.into_iter().map(|row| row.into_inner().unwrap()).collect();
            if rows.iter().any(|row| row.len() != w + 2 * pad) {
                // A runner that skipped rows (its job overtaken): no mirror.
                return self;
            }
            let data: Vec<[f32; 4]> = rows.iter().flatten().map(|c| [c.x, c.y, c.z, 1.0]).collect();
            self.outside = Some(SummedArea::build(&EnvMap { width: w + 2 * pad, height: h, data }, |t| [t[0] as f64, t[1] as f64, t[2] as f64]));
        }
        if proxies.is_empty() {
            return self;
        }
        let lobes = self.mirror_lobes(&proxies);
        let mut lights = Vec::new();
        let mut held = 0;
        // The lights a layer serves, each with the texel it wants and the width that gives.
        let mut want_layer = Vec::new();
        for (k, (proxy, (finest, widest))) in proxies.into_iter().zip(lobes).enumerate() {
            let want = (0.5 * finest).max(2.0 * texel);
            // (under the open sky a light whose reach is known has a layer over that reach alone, `layer_crop`: it
            // costs what the light covers, so it is as fine as its finest lobe wants while that crop costs no more than
            // a whole layer MIRROR_LAYER_MAX wide, below)
            let most = if self.open[CEILING] && support(k).is_some() { usize::MAX } else { MIRROR_LAYER_MAX };
            let w = ((std::f32::consts::TAU / want).ceil() as usize).clamp(MIRROR_LAYER_MIN, most).next_multiple_of(2);
            if !(widest > std::f32::consts::TAU / w as f32) {
                lights.push(MirrorLight { entry: k, proxy, layer: None, first: false });
                continue;
            }
            if want < std::f32::consts::TAU / w as f32 {
                held += 1;
            }
            want_layer.push((k, proxy, w));
        }
        let n = want_layer.len();
        let (group, places) = mirror_groups(want_layer.iter().map(|&(_, proxy, _)| proxy).collect());
        if places.len() < n {
            log!("hdri room: {n} lights mirror in the floor through {} blurred layers (at most {MIRROR_LAYERS_MAX}), those standing nearest one another sharing one", places.len());
        }
        let mut layers = Vec::new();
        let mut narrowed = 0;
        let t0 = std::time::Instant::now();
        for (g, place) in places.into_iter().enumerate() {
            let members: Vec<usize> = (0..n).filter(|&i| group[i] == g).collect();
            let mut w = members.iter().map(|&i| want_layer[i].2).max().unwrap_or(MIRROR_LAYER_MIN);
            let entries: Vec<usize> = members.iter().map(|&i| want_layer[i].0).collect();
            // Under the open sky the layer is drawn over its lights' reach alone (`layer_crop`), the rest of it black.
            let reach: Option<Vec<(Vec3f, f32)>> = if self.open[CEILING] { entries.iter().map(|&k| support(k)).collect() } else { None };
            let crop = match &reach {
                None => LayerCrop::whole(w, w / 2),
                Some(cones) => loop {
                    // A crop wider than MIRROR_LAYER_MAX's whole layer (a reach round the zenith takes whole rows, one a
                    // quarter turn wide the whole layer) is drawn coarser until it costs no more than that layer did:
                    // its finest lobes then draw directly, a little sharp, as a held layer's do.
                    let crop = layer_crop(cones, w, w / 2);
                    if w <= MIRROR_LAYER_MAX || crop.w * crop.h <= MIRROR_LAYER_MAX * MIRROR_LAYER_MAX / 2 {
                        break crop;
                    }
                    w = (w / 2).max(MIRROR_LAYER_MAX).next_multiple_of(2);
                    narrowed += 1;
                },
            };
            let (h, layer_texel) = (w / 2, std::f32::consts::TAU / w as f32);
            let LayerCrop { x0, y0, w: cw, h: ch } = crop;
            // (a layer that sums several lights also keeps where each one's light lies and how much it holds, its
            // luminance over the texels' solid angles: its facets' Fresnel is theirs, `MirrorLayer::centres`)
            let shared = members.len() > 1;
            type Row = (Vec<Vec3f>, Vec<(f32, Vec3f)>);
            let rows: Vec<std::sync::Mutex<Row>> = (0..ch).map(|_| std::sync::Mutex::new((Vec::new(), Vec::new()))).collect();
            run(ch, &|y| {
                let mut each = vec![(0.0f32, Vec3f::default()); if shared { entries.len() } else { 0 }];
                let row = (x0..x0 + cw)
                    .map(|x| {
                        let d = equirect_uv_to_dir([(x as f32 + 0.5) / w as f32, ((y0 + y) as f32 + 0.5) / h as f32]);
                        let d = vec3f(d[0], d[1], d[2]);
                        if !shared {
                            return entries.iter().fold(Vec3f::default(), |sum, &k| sum + light(k, d, layer_texel));
                        }
                        let solid = (1.0 - d.y * d.y).max(0.0).sqrt();
                        entries.iter().zip(each.iter_mut()).fold(Vec3f::default(), |sum, (&k, at)| {
                            let c = light(k, d, layer_texel);
                            let held = luminance(c) * solid;
                            *at = (at.0 + held, at.1 + d * held);
                            sum + c
                        })
                    })
                    .collect();
                *rows[y].lock().unwrap() = (row, each);
            });
            let (rows, each): (Vec<Vec<Vec3f>>, Vec<Vec<(f32, Vec3f)>>) = rows.into_iter().map(|row| row.into_inner().unwrap()).unzip();
            if rows.iter().any(|row| row.len() != cw) {
                // A runner that skipped rows (its job overtaken): no mirror.
                return self;
            }
            let data: Vec<[f32; 4]> = rows.iter().flatten().map(|c| [c.x, c.y, c.z, 1.0]).collect();
            if !data.iter().any(|t| t[0] > 0.0 || t[1] > 0.0 || t[2] > 0.0) {
                continue;
            }
            let point = (members.len() == 1).then(|| LayerPoint::of(&data, crop, w, h));
            let sat = SummedArea::build(&EnvMap { width: cw, height: ch, data }, |t| [t[0] as f64, t[1] as f64, t[2] as f64]);
            let table = LayerTable { sat, x0: x0 as f64, y0: y0 as f64, w, h };
            let layer = layers.len();
            lights.extend(members.iter().map(|&i| MirrorLight { entry: want_layer[i].0, proxy: want_layer[i].1, layer: Some(layer), first: false }));
            let centres: Vec<(Vec3f, f32)> = if shared {
                // each light where its own light's middle lies, out to its own place, weighted by what it holds
                members
                    .iter()
                    .enumerate()
                    .filter_map(|(m, &i)| {
                        let (held, toward) = each.iter().fold((0.0f32, Vec3f::default()), |(a, b), row| (a + row[m].0, b + row[m].1));
                        let d = (held > 0.0 && toward.length() > 0.0).then(|| toward.normalize())?;
                        let t = want_layer[i].1.meet(Vec3f::default(), d, f32::INFINITY)?;
                        Some((d * t, held))
                    })
                    .collect()
            } else {
                point
                    .and_then(|p| {
                        let d = equirect_uv_to_dir([(p.x / w as f64) as f32, (p.y / h as f64) as f32]);
                        let d = vec3f(d[0], d[1], d[2]);
                        let t = place.meet(Vec3f::default(), d, f32::INFINITY)?;
                        Some((d * t, 1.0))
                    })
                    .into_iter()
                    .collect()
            };
            layers.push(MirrorLayer { proxy: place, table, texel: layer_texel, point, centres });
        }
        if self.open[CEILING] && !layers.is_empty() {
            let bytes: usize = layers.iter().map(|layer| layer.table.bytes()).sum();
            let widths: Vec<usize> = layers.iter().map(|layer| layer.table.width()).collect();
            // (said when the layers change, not on every rebake of a slider's drag)
            static SAID: std::sync::Mutex<Option<(Vec<usize>, usize)>> = std::sync::Mutex::new(None);
            let said = SAID.lock().map(|mut said| said.replace((widths.clone(), bytes)) == Some((widths.clone(), bytes))).unwrap_or(false);
            if !said {
                log!("hdri room: {} mirror layer(s) under the open sky, {widths:?} wide, {:.2} MB, built in {:.0} ms", layers.len(), bytes as f64 / 1048576.0, t0.elapsed().as_secs_f64() * 1000.0);
            }
        }
        if narrowed > 0 {
            log!("hdri room: {narrowed} halving(s) of open-sky mirror layers whose lights' reach covers more than a whole layer {MIRROR_LAYER_MAX} wide; their finest lobes draw directly");
        }
        if held > 0 {
            // A bound that degrades says so: those lobes are drawn directly, a little sharp.
            log!(
                "hdri room: the floor mirrors {held} light(s) through layers held to {MIRROR_LAYER_MAX} wide; lobes under {:.2} degrees draw them directly",
                (2.0 * std::f32::consts::TAU / MIRROR_LAYER_MAX as f32).to_degrees()
            );
        }
        if !lights.is_empty() {
            lights.sort_by_key(|l| l.entry);
            let mut read = vec![false; layers.len()];
            for l in &mut lights {
                if let Some(g) = l.layer {
                    l.first = !read[g];
                    read[g] = true;
                }
            }
            self.mirror = Some(Mirror { lights, layers, nested: self.open[CEILING] });
        }
        self
    }

    /// The narrowest and the widest lobe (`mirror_lobe`) the glossy floor
    /// has where each of `proxies` is mirrored, over MIRROR_PROBE_W x
    /// MIRROR_PROBE_H view directions down to the floor; (inf, 0) for one
    /// no floor point mirrors. A lobe between the probes reads a layer a
    /// little coarser or sharper than it would want, never a missing one:
    /// a lobe narrower than the layer's texel draws directly.
    fn mirror_lobes(&self, proxies: &[MirrorProxy]) -> Vec<(f32, f32)> {
        let mut lobes = vec![(f32::INFINITY, 0.0f32); proxies.len()];
        for j in 0..MIRROR_PROBE_H {
            let elevation = -std::f32::consts::FRAC_PI_2 * (j as f32 + 0.5) / MIRROR_PROBE_H as f32;
            let (sin_el, cos_el) = elevation.sin_cos();
            for i in 0..MIRROR_PROBE_W {
                let (sin_az, cos_az) = (std::f32::consts::TAU * (i as f32 + 0.5) / MIRROR_PROBE_W as f32).sin_cos();
                let d = vec3f(cos_el * sin_az, sin_el, -cos_el * cos_az);
                let Some(hit) = self.cast(Vec3f::default(), d) else { continue };
                if hit.open || !(hit.normal.y > 0.999) {
                    continue;
                }
                let (gloss, roughness) = self.gloss_of(&hit);
                // (a wet floor's film and water mirror where its dry face does not: a matte deck after rain, gloss 0,
                // mirrors the lights in its wet patches (`radiance_of`'s states), and without their lobes here no
                // light had a layer, so each patch drew a small floodlight's face at its texel's one mirrored ray,
                // unfiltered: lone white texels a thousand times the sky beside ones that missed it)
                let wet = self.puddles > 0.0 && hit.plane == Some(FLOOR) && self.floor_ground().is_none();
                if !(gloss > 0.0) && !wet {
                    continue;
                }
                let r = vec3f(d.x, -d.y, d.z);
                let o = hit.pos + vec3f(0.0, 1.0e-4, 0.0);
                let reach = self.cast(o, r).map_or(f32::INFINITY, |back| back.t);
                // (a wet roof's film mirrors through narrower lobes than its dry floor: a near mirror where its texel
                // resolves the deck's waves, `FILM_ROUGHNESS`, so its glints are never one of the layer's texels across)
                let film = if self.open[CEILING] && self.puddles > 0.0 { roughness.min(FILM_ROUGHNESS) } else { roughness };
                // (under the open sky a lobe is r.y of its height wide, `open_lobe`: its layer must hold that width,
                // or a small light's column is one of the layer's texels across, a bar with straight sides)
                let finest = |s: f32| if self.open[CEILING] { open_lobe(s, r).0 } else { s };
                for (proxy, lobe) in proxies.iter().zip(lobes.iter_mut()) {
                    let Some(t) = proxy.meet(o, r, reach) else { continue };
                    let len = (o + r * t).length();
                    let s = mirror_lobe(roughness, t, len);
                    *lobe = (lobe.0.min(finest(mirror_lobe(film, t, len))), lobe.1.max(s));
                }
            }
        }
        lobes
    }

    pub fn lights(&self) -> &[RoomLight] {
        &self.lights
    }

    /// Plane `k`'s extent in its own coordinates (`plane_uv`).
    fn plane_range(&self, k: usize) -> ((f32, f32), (f32, f32)) {
        let (lo, hi) = (self.min, self.max);
        match (k, &self.arch) {
            (FLOOR | CEILING, _) => ((lo.x, hi.x), (lo.z, hi.z)),
            // (an arched room's side walls stop at the springings)
            (WEST | EAST, Some(arch)) => ((lo.z, hi.z), (lo.y, lo.y + arch.wall)),
            (WEST | EAST, None) => ((lo.z, hi.z), (lo.y, hi.y)),
            (VAULT, Some(arch)) => ((lo.z, hi.z), (0.0, arch.length())),
            _ => ((lo.x, hi.x), (lo.y, hi.y)),
        }
    }

    /// The point of plane `k` at its own coordinates (u, v).
    fn plane_point(&self, k: usize, u: f32, v: f32) -> Vec3f {
        match k {
            FLOOR => vec3f(u, self.min.y, v),
            CEILING => vec3f(u, self.max.y, v),
            WEST => vec3f(self.min.x, v, u),
            EAST => vec3f(self.max.x, v, u),
            NORTH => vec3f(u, v, self.min.z),
            VAULT => {
                let q = self.arch.as_ref().map_or(Vec2f::default(), |arch| arch.point(v));
                vec3f(0.5 * (self.min.x + self.max.x) + q.x, self.min.y + q.y, u)
            }
            _ => vec3f(u, v, self.max.z),
        }
    }

    /// The vault's normal into the room at its `s` (VAULT's v).
    fn vault_normal(&self, s: f32) -> Vec3f {
        let n = self.arch.as_ref().map_or(vec2f(0.0, -1.0), |arch| arch.normal(s));
        vec3f(n.x, n.y, 0.0)
    }

    /// The point `p` of plane `k` in the plane's own coordinates (`plane_uv`; the vault's (z, s)).
    fn uv(&self, k: usize, p: Vec3f) -> (f32, f32) {
        match &self.arch {
            Some(arch) if k == VAULT => (p.z, arch.s_at(self.across(p))),
            _ => plane_uv(k, p),
        }
    }

    /// Plane `k` stands open at the height `y` (the room's frame): an open side, or a closed wall over its parapet.
    fn open_at(&self, k: usize, y: f32) -> bool {
        self.open[k] || (k >= WEST && self.parapet.is_some_and(|top| y > top))
    }

    /// The distance from inside the room to its surface (positive inside).
    fn sdf(&self, p: Vec3f) -> f32 {
        let ceiling = self.max.y - p.y;
        let up = p.y - self.min.y;
        let r = self.cove;
        let cove = |a: f32, b: f32| if a < r && b < r { r - ((r - a) * (r - a) + (r - b) * (r - b)).sqrt() } else { a.min(b) };
        let below = match self.walls {
            CoveWalls::None => (p.x - self.min.x).min(self.max.x - p.x).min(p.z - self.min.z).min(self.max.z - p.z).min(up),
            CoveWalls::Back => {
                let others = (p.x - self.min.x).min(self.max.x - p.x).min(self.max.z - p.z);
                cove(p.z - self.min.z, up).min(others)
            }
            CoveWalls::All => {
                // The walls are a rounded rectangle in plan, its corners as
                // round as the cove; a corner beside an open wall is square
                // (the closed wall just ends there), so a mouth has no jambs;
                // over a parapet's top the walls stand open, so every corner is.
                let c = (self.min + self.max) * 0.5;
                let half = (self.max - self.min) * 0.5;
                let (east, south) = (p.x > c.x, p.z > c.z);
                let side = if east { self.open[EAST] } else { self.open[WEST] };
                let end = if south { self.open[SOUTH] } else { self.open[NORTH] };
                let over = self.parapet.is_some_and(|top| p.y > top);
                let round = if side || end || over { 0.0 } else { r };
                let qx = (p.x - c.x).abs() - (half.x - round);
                let qz = (p.z - c.z).abs() - (half.z - round);
                let outside = (qx.max(0.0) * qx.max(0.0) + qz.max(0.0) * qz.max(0.0)).sqrt() + qx.max(qz).min(0.0) - round;
                cove(-outside, up)
            }
        };
        below.min(ceiling)
    }

    /// Which walls (WEST .. SOUTH) `a` or `b` comes near enough for their
    /// styled openings to matter, by `bound` of the wall's `WallReach`. A
    /// wall's bound is on the place along its way out, so where both ends of
    /// a segment lie further in, the whole segment does. A wall with nothing
    /// styled (an infinite bound) is never near; a place or a bound that is
    /// not a number is.
    fn near_walls(&self, a: Vec3f, b: Vec3f, bound: impl Fn(&WallReach) -> f32) -> [bool; 6] {
        let mut near = [false; 6];
        for k in WEST..=SOUTH {
            let bound = bound(&self.reach[k]);
            if bound == f32::INFINITY {
                continue;
            }
            near[k] = !(along_out(k, a) < bound && along_out(k, b) < bound);
        }
        near
    }

    /// Where a ray from `o` (inside the room) along `d` (unit) meets the room:
    /// its shell (`cast_shell`), or nearer, a styled window's surround.
    pub fn cast(&self, o: Vec3f, d: Vec3f) -> Option<Hit> {
        self.cast_seen(o, d, 0.0)
    }

    /// `cast` for a lookup whose footprint is `foot` radians across (a
    /// map's texel): a styled window's bars are at least as wide as that
    /// footprint where the ray meets them (`Styled::trace`).
    fn cast_seen(&self, o: Vec3f, d: Vec3f, foot: f32) -> Option<Hit> {
        let hit = self.cast_built(o, d, foot);
        if self.parts.is_empty() && self.plant.parts.is_empty() {
            return hit;
        }
        let hit = if self.parts.is_empty() {
            hit
        } else {
            match self.cast_parts(o, d, hit.map_or(f32::INFINITY, |h| h.t)) {
                Some((t, normal, part)) => Some(Hit { t, pos: o + d * t, normal, plane: None, open: false, window: WindowPart::None, paint: None, part: Some(part as u16) }),
                None => hit,
            }
        };
        match self.cast_plant(o, d, hit.map_or(f32::INFINITY, |h| h.t)) {
            Some((t, normal, k)) => Some(Hit { t, pos: o + d * t, normal, plane: None, open: false, window: WindowPart::None, paint: None, part: Some((self.parts.len() + k) as u16) }),
            None => hit,
        }
    }

    /// Whether the room has solid parts standing in it (a parking deck's columns and beams, a roof's plant).
    pub fn has_parts(&self) -> bool {
        !self.parts.is_empty() || !self.plant.parts.is_empty()
    }

    /// Whether a solid part of the room stands nearer than `t` metres along `d` (unit) from the camera: what is
    /// that far off along `d` (a light on its face, `Studio::draw_lights`) is hidden behind it.
    pub fn hides(&self, d: Vec3f, t: f32) -> bool {
        (!self.parts.is_empty() && self.cast_parts(Vec3f::default(), d, t).is_some()) || (!self.plant.parts.is_empty() && self.cast_plant(Vec3f::default(), d, t).is_some())
    }

    /// Whether pipes hang under the room's slab (a parking deck's services, `pipes_hide`).
    pub fn has_pipes(&self) -> bool {
        self.services.is_some()
    }

    /// How much of a look along `d` (unit) from the camera the service pipes hung under a deck's slab (`Services`)
    /// cover nearer than `t` metres (0 to 1, their edges faded over the rigging's footprint): a light whose face lies
    /// that far off is hidden by that share (`Studio::draw_lights`, round 4b: the mains over the aisle pass under every
    /// row of battens). 0 in a room without them.
    pub fn pipes_hide(&self, d: Vec3f, t: f32) -> f32 {
        let Some(services) = &self.services else { return 0.0 };
        let mut hits = RIGGING_HITS.with(|h| std::mem::take(&mut *h.borrow_mut()));
        hits.clear();
        self.services_along(services, Vec3f::default(), d, t, 0.5 * LINE_FOOT, 0.0, &mut hits);
        let open = hits.iter().fold(1.0f32, |open, hit| open * (1.0 - hit.1.clamp(0.0, 1.0)));
        RIGGING_HITS.with(|h| *h.borrow_mut() = hits);
        1.0 - open
    }

    /// Where a ray from `o` along `d` (unit) first enters a part of the roof's plant within `reach` metres: the
    /// distance, the face's normal and the part's index in the plant. A group whose box the ray misses within the reach
    /// costs that one box test.
    fn cast_plant(&self, o: Vec3f, d: Vec3f, reach: f32) -> Option<(f32, Vec3f, usize)> {
        let mut best: Option<(f32, Vec3f, usize)> = None;
        for &(lo, hi, start, end) in &self.plant.groups {
            let reach = best.map_or(reach, |b| b.0);
            let (mut t0, mut t1) = (0.0f32, reach);
            let mut miss = false;
            for (o, d, lo, hi) in [(o.x, d.x, lo.x, hi.x), (o.y, d.y, lo.y, hi.y), (o.z, d.z, lo.z, hi.z)] {
                if d.abs() < 1.0e-9 {
                    miss |= o < lo || o > hi;
                    continue;
                }
                let (a, b) = if d > 0.0 { ((lo - o) / d, (hi - o) / d) } else { ((hi - o) / d, (lo - o) / d) };
                t0 = t0.max(a);
                t1 = t1.min(b);
            }
            if miss || t0 > t1 {
                continue;
            }
            for (k, part) in self.plant.parts[start..end].iter().enumerate() {
                if let Some((t, normal)) = room_plant::cast(part, o, d, best.map_or(reach, |b| b.0)) {
                    best = Some((t, normal, start + k));
                }
            }
        }
        best
    }

    /// The share of the sky a floor point `x` sees that the roof's plant hides (`room_plant::box_hides_sky` over its
    /// parts near it, a cylinder as its box), fading out over the last quarter of its reach: four times the mean of
    /// its width and its top's height (geometric), past which it hides under a hundredth of the sky: the dark under a
    /// raised unit and at the foot of each. Parts narrower than 10 cm (legs, rods) are left out.
    fn plant_hides_sky(&self, x: Vec3f) -> f32 {
        let mut open = 1.0f32;
        for &(lo, hi, start, end) in &self.plant.groups {
            let reach = 4.0 * ((hi.x - lo.x).max(hi.z - lo.z) * (hi.y - self.min.y)).sqrt();
            let gap = vec3f((lo.x - x.x).max(x.x - hi.x).max(0.0), 0.0, (lo.z - x.z).max(x.z - hi.z).max(0.0)).length();
            if gap >= reach {
                continue;
            }
            for part in &self.plant.parts[start..end] {
                let (size, tall) = ((part.hi.x - part.lo.x).max(part.hi.z - part.lo.z), part.hi.y - self.min.y);
                if size < 0.1 {
                    continue;
                }
                let gap = vec3f((part.lo.x - x.x).max(x.x - part.hi.x).max(0.0), 0.0, (part.lo.z - x.z).max(x.z - part.hi.z).max(0.0)).length();
                let reach = 4.0 * (size * tall).sqrt();
                if gap >= reach {
                    continue;
                }
                let hidden = room_plant::box_hides_sky(x, part.lo, part.hi) * (1.0 - smooth(0.75 * reach, reach, gap));
                open *= 1.0 - hidden;
            }
        }
        1.0 - open
    }

    /// Whether the roof's plant (its bodies and its thick rods) stands between point `o` (lifted off its face) and a
    /// light at `to`: its shadow.
    fn plant_shades(&self, o: Vec3f, to: Vec3f) -> bool {
        let way = to - o;
        let far = way.length();
        if !(far > 1.0e-4) {
            return false;
        }
        let d = way * (1.0 / far);
        self.cast_plant(o, d, far - 0.05).is_some() || self.plant_rods_block(o, d, far - 0.05)
    }

    /// Whether a ray from `o` along `d` (unit) passes through one of the plant's rods at least PLANT_ROD_SHADOW_R thick
    /// within `reach` metres; a group whose box the ray misses costs that one box test.
    fn plant_rods_block(&self, o: Vec3f, d: Vec3f, reach: f32) -> bool {
        for (&(lo, hi, _, _), rods) in self.plant.groups.iter().zip(&self.plant.rods) {
            if !rods.iter().any(|r| r.2 >= PLANT_ROD_SHADOW_R) {
                continue;
            }
            let (mut t0, mut t1) = (0.0f32, reach);
            let mut miss = false;
            for (o, d, lo, hi) in [(o.x, d.x, lo.x, hi.x), (o.y, d.y, lo.y, hi.y), (o.z, d.z, lo.z, hi.z)] {
                if d.abs() < 1.0e-9 {
                    miss |= o < lo || o > hi;
                    continue;
                }
                let (a, b) = if d > 0.0 { ((lo - o) / d, (hi - o) / d) } else { ((hi - o) / d, (lo - o) / d) };
                t0 = t0.max(a);
                t1 = t1.min(b);
            }
            if miss || t0 > t1 {
                continue;
            }
            for &(a, b, radius, _) in rods.iter().filter(|r| r.2 >= PLANT_ROD_SHADOW_R) {
                if let Some((t, gap, _)) = ray_to_segment(d, a - o, b - o) {
                    if t > 1.0e-3 && t < reach && gap < radius {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Where a ray from `o` along `d` (unit) first enters a solid part within `reach` metres: the distance, the
    /// face's normal (out of the part) and the part. None from inside a part (the camera never stands in one).
    fn cast_parts(&self, o: Vec3f, d: Vec3f, reach: f32) -> Option<(f32, Vec3f, usize)> {
        let mut best: Option<(f32, Vec3f, usize)> = None;
        for (i, part) in self.parts.iter().enumerate() {
            let (mut t0, mut t1) = (0.0f32, best.map_or(reach, |b| b.0));
            let mut normal = Vec3f::default();
            let mut miss = false;
            for (o, d, lo, hi, axis) in [
                (o.x, d.x, part.lo.x, part.hi.x, vec3f(1.0, 0.0, 0.0)),
                (o.y, d.y, part.lo.y, part.hi.y, vec3f(0.0, 1.0, 0.0)),
                (o.z, d.z, part.lo.z, part.hi.z, vec3f(0.0, 0.0, 1.0)),
            ] {
                if d.abs() < 1.0e-9 {
                    if o < lo || o > hi {
                        miss = true;
                        break;
                    }
                    continue;
                }
                let (a, b, n) = if d > 0.0 { ((lo - o) / d, (hi - o) / d, -axis) } else { ((hi - o) / d, (lo - o) / d, axis) };
                if a > t0 {
                    t0 = a;
                    normal = n;
                }
                t1 = t1.min(b);
                if t0 > t1 {
                    miss = true;
                    break;
                }
            }
            if !miss && t0 > 1.0e-5 {
                best = Some((t0, normal, i));
            }
        }
        best
    }

    /// The room's shell and its windows' surrounds along the ray (`cast_seen` before the parts standing in it).
    fn cast_built(&self, o: Vec3f, d: Vec3f, foot: f32) -> Option<Hit> {
        let hit = self.cast_shell(o, d, foot);
        if !self.styled {
            return hit;
        }
        // A wall whose parts neither end of the ray comes near has none on the way: the ray is straight.
        let near = match hit {
            Some(h) => self.near_walls(o, o + d * h.t, |r| r.parts),
            None => [true; 6],
        };
        let mut best: Option<(f32, Vec3f, Vec3f, Paint)> = None;
        for w in &self.real {
            if !near[w.plane] {
                continue;
            }
            let Some(styled) = &w.styled else { continue };
            let reach = best.map_or(hit.map_or(f32::INFINITY, |h| h.t), |b| b.0);
            if let Some((t, n, paint)) = styled.parts(w.local(o), w.local_dir(d), reach) {
                best = Some((t, w.world(n), styled.albedo(paint, 1.0), paint));
            }
        }
        match best {
            Some((t, normal, albedo, paint)) => {
                let window = if paint == Paint::Door { WindowPart::Door } else { WindowPart::Surround };
                Some(Hit { t, pos: o + d * t, normal, plane: None, open: false, window, paint: Some(albedo), part: None })
            }
            None => hit,
        }
    }

    /// Where a ray from `o` (inside the room) along `d` (unit) meets the
    /// room's walls, floor, ceiling and coves, and the real windows in them.
    fn cast_shell(&self, o: Vec3f, d: Vec3f, foot: f32) -> Option<Hit> {
        let exit = |lo: Vec3f, hi: Vec3f| -> (f32, Vec3f) {
            let mut t = f32::INFINITY;
            let mut n = Vec3f::default();
            let mut axis = |o: f32, d: f32, lo: f32, hi: f32, n_lo: Vec3f| {
                if d > 1.0e-9 {
                    let s = (hi - o) / d;
                    if s < t {
                        t = s;
                        n = -n_lo;
                    }
                } else if d < -1.0e-9 {
                    let s = (lo - o) / d;
                    if s < t {
                        t = s;
                        n = n_lo;
                    }
                }
            };
            axis(o.x, d.x, lo.x, hi.x, vec3f(1.0, 0.0, 0.0));
            axis(o.y, d.y, lo.y, hi.y, vec3f(0.0, 1.0, 0.0));
            axis(o.z, d.z, lo.z, hi.z, vec3f(0.0, 0.0, 1.0));
            (t, n)
        };
        let (t_box, n_box) = exit(self.min, self.max);
        if !t_box.is_finite() || !(t_box > 0.0) {
            return None;
        }
        // An arched room is convex: the ray leaves through the vault where the arc's exit comes first, else through the
        // box's floor, side walls (under the springings) or ends (inside the outline), as a box room's.
        if let Some(arch) = &self.arch {
            let t = arch.exit(self.across(o), vec2f(d.x, d.y));
            if t <= t_box {
                let pos = o + d * t;
                let n = arch.normal_at(self.across(pos));
                return Some(Hit { t, pos, normal: vec3f(n.x, n.y, 0.0), plane: Some(VAULT), open: false, window: WindowPart::None, paint: None, part: None });
            }
        }
        let at = o + d * t_box;
        if self.cove <= 0.0 || self.sdf(at) > -1.0e-4 {
            let plane = plane_of(n_box);
            let open = self.open_at(plane, at.y);
            if !open && plane >= WEST {
                for w in self.real.iter().filter(|w| w.plane == plane) {
                    let Some(styled) = &w.styled else {
                        let Some((s, normal, part)) = w.trace(at, d) else { continue };
                        let (t, pos) = (t_box + s, at + d * s);
                        return Some(match part {
                            WindowPart::Glass(_) => Hit { t, pos, normal, plane: Some(plane), open: true, window: part, paint: None, part: None },
                            _ => Hit { t, pos, normal, plane: None, open: false, window: part, paint: None, part: None },
                        });
                    };
                    let q = at - w.center;
                    if !(q.dot(w.u).abs() <= w.half.x && q.dot(w.v).abs() <= w.half.y) {
                        continue;
                    }
                    let Some(m) = styled.trace(w.local(at), w.local_dir(d), 0.5 * foot * (o - at).length()) else { continue };
                    let (t, pos, normal) = (t_box + m.s, at + d * m.s, w.world(m.normal));
                    return Some(match m.met {
                        Met::Glass(glass) => Hit { t, pos, normal, plane: Some(plane), open: true, window: WindowPart::Glass(glass), paint: None, part: None },
                        Met::Open => Hit { t, pos, normal, plane: Some(plane), open: true, window: WindowPart::Glass(0.0), paint: None, part: None },
                        Met::Solid { paint, shade, reveal } => {
                            let window = match paint {
                                _ if reveal => WindowPart::Reveal,
                                Paint::Door => WindowPart::Door,
                                Paint::Surround | Paint::Metal => WindowPart::Surround,
                                _ => WindowPart::Frame,
                            };
                            Hit { t, pos, normal, plane: None, open: false, window, paint: Some(styled.albedo(paint, shade)), part: None }
                        }
                    });
                }
            }
            return Some(Hit { t: t_box, pos: at, normal: n_box, plane: Some(plane), open, window: WindowPart::None, paint: None, part: None });
        }
        // In a cove: the surface is between the box the cove rounds off and the planes.
        let r = self.cove;
        let inner_lo = vec3f(
            if self.walls == CoveWalls::All { self.min.x + r } else { self.min.x },
            self.min.y + r,
            self.min.z + r,
        );
        let inner_hi = vec3f(
            if self.walls == CoveWalls::All { self.max.x - r } else { self.max.x },
            self.max.y,
            if self.walls == CoveWalls::All { self.max.z - r } else { self.max.z },
        );
        let inside = o.x > inner_lo.x && o.x < inner_hi.x && o.y > inner_lo.y && o.z > inner_lo.z && o.z < inner_hi.z;
        let mut lo = if inside { exit(inner_lo, inner_hi).0.max(0.0) } else { 0.0 };
        let mut hi = t_box;
        for _ in 0..18 {
            let mid = 0.5 * (lo + hi);
            if self.sdf(o + d * mid) > 0.0 {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let t = 0.5 * (lo + hi);
        let pos = o + d * t;
        // The cove's normal from its distance's gradient.
        let e = 1.0e-3 * r.max(0.1);
        let g = vec3f(
            self.sdf(pos + vec3f(e, 0.0, 0.0)) - self.sdf(pos - vec3f(e, 0.0, 0.0)),
            self.sdf(pos + vec3f(0.0, e, 0.0)) - self.sdf(pos - vec3f(0.0, e, 0.0)),
            self.sdf(pos + vec3f(0.0, 0.0, e)) - self.sdf(pos - vec3f(0.0, 0.0, e)),
        );
        let normal = if g.length() > 1.0e-12 { g.normalize() } else { n_box };
        Some(Hit { t, pos, normal, plane: None, open: false, window: WindowPart::None, paint: None, part: None })
    }

    /// The surface where `hit` lands, seen at a footprint `foot` metres
    /// across (`foot`): the floor's (the ground's on the flat floor of a room
    /// standing on it), turned up through a cove into the wall's, or the
    /// ceiling's, each its material's (`room_material`) or its flat colour.
    /// A window's reveal is the wall's material on its own faces.
    fn surface(&self, hit: &Hit, foot: f32) -> Surface {
        let flat = |albedo: Vec3f| Surface { albedo, gloss: 1.0, roughness: 0.0, pits: 0.0, tilt: (0.0, 0.0), skin: 0.0 };
        if let Some(part) = hit.part {
            let i = part as usize;
            if let Some(piece) = i.checked_sub(self.parts.len()).and_then(|k| self.plant.parts.get(k)) {
                return room_plant::surface(piece, &self.plant.looks[piece.look as usize], hit.pos, hit.normal, foot, self.wear);
            }
            return self.part_surface(i, hit, foot);
        }
        if let Some(paint) = hit.paint {
            return flat(paint);
        }
        // the frame and the bars are white paint, a little off the wall's colour
        match hit.window {
            WindowPart::Reveal => return self.side_surface(Side::Wall, hit.pos, hit.normal, foot),
            WindowPart::Bar => return flat(vec3f(0.78, 0.78, 0.76)),
            _ => {}
        }
        // (an arched room's vault is its ceiling, however steeply it turns down toward the springings)
        if hit.plane == Some(VAULT) {
            return self.purlined(self.side_surface(Side::Ceiling, hit.pos, hit.normal, foot), hit, foot);
        }
        if hit.normal.y < -0.5 {
            return self.side_surface(Side::Ceiling, hit.pos, hit.normal, foot);
        }
        let k = smooth(0.25, 0.95, hit.normal.y);
        let floor = || match self.floor_ground().filter(|_| hit.plane == Some(FLOOR)) {
            Some(ground) => flat((ground.at)(hit.pos).albedo),
            None => self.side_surface(Side::Floor, hit.pos, hit.normal, foot),
        };
        if k >= 1.0 {
            return floor();
        }
        let wall = self.side_surface(Side::Wall, hit.pos, hit.normal, foot);
        // (the painted band runs along the walls themselves, not round a window's parts or up a cove)
        let wall = if hit.plane.is_some_and(|plane| plane >= WEST) && hit.window == WindowPart::None {
            let height = hit.pos.y - self.min.y;
            let wall = self.banded(wall, self.wall, height, foot);
            match &self.marks {
                Some(marks) => {
                    let along = if hit.normal.z.abs() > 0.5 { (self.min.x, self.max.x) } else { (self.min.z, self.max.z) };
                    marks.on_wall(wall, self.wall, hit.pos, hit.normal, along, height, foot)
                }
                None => wall,
            }
        } else {
            wall
        };
        // (an arched room's girts along its walls)
        let wall = if self.purlins.is_some() { self.purlined(wall, hit, foot) } else { wall };
        let wall = if self.steel.is_some() { self.columned(wall, hit, foot) } else { wall };
        if k <= 0.0 {
            return wall;
        }
        let floor = floor();
        Surface {
            albedo: wall.albedo + (floor.albedo - wall.albedo) * k,
            gloss: wall.gloss + (floor.gloss - wall.gloss) * k,
            roughness: wall.roughness + (floor.roughness - wall.roughness) * k,
            pits: wall.pits + (floor.pits - wall.pits) * k,
            tilt: (floor.tilt.0 * k, floor.tilt.1 * k),
            skin: floor.skin * k,
        }
    }

    /// The surface of part `i` (a column, a beam) at `hit`: a column is the walls' material in the walls' colour, up
    /// from the floor, each column its own stretch of it, with the painted band round its foot; a beam the
    /// ceiling's, its soffit as the ceiling lies and its sides as walls under the ceiling's seam.
    fn part_surface(&self, i: usize, hit: &Hit, foot: f32) -> Surface {
        let part = &self.parts[i];
        match part.kind {
            PartKind::Column | PartKind::Beam => {}
            // (a parapet's body is the wall moved in: its face reads the wall's material where it stands, in the
            // coping's shade just under its drip)
            PartKind::Parapet => {
                let surface = self.side_surface(Side::Wall, hit.pos, hit.normal, foot);
                let under = part.hi.y - hit.pos.y;
                let shade = 1.0 - DRIP_SHADE * stripe(under - 0.5 * DRIP_SHADE_M, 0.5 * DRIP_SHADE_M, foot);
                return Surface { albedo: surface.albedo * shade, ..surface };
            }
            _ => return self.roof_part_surface(part, i, hit, foot),
        }
        let soffit = part.kind == PartKind::Beam && hit.normal.y < -0.5;
        let (base, material) = match part.kind {
            PartKind::Column => (self.wall, self.wall_material),
            _ => (self.ceiling, self.ceiling_material),
        };
        let height = hit.pos.y - self.min.y;
        let surface = match material {
            Some(material) => {
                let along = if hit.normal.x.abs() > 0.5 { hit.pos.z } else { hit.pos.x };
                let (side, u, v) = if soffit { (Side::Ceiling, hit.pos.x, hit.pos.z) } else { (Side::Wall, along + 3.7 * i as f32, height) };
                let (seam_m, top_m) = if soffit { (f32::INFINITY, f32::INFINITY) } else { (height, self.max.y - hit.pos.y) };
                // (a column's faces and a beam's are cast whole: the walls' panels out of true are not theirs)
                let weather = Weather { side, seam_m, top_m, amount: self.wear, open_m: f32::INFINITY, mouths: [(f32::INFINITY, 0.0); 4], uneven: 0.0, look: (0.0, 0.0), dew: 0.0, rain: 0.0, barrel: None };
                room_material::surface(material, base, u, v, foot, &weather, 0x51ed_270bu32.wrapping_mul(i as u32 + 7))
            }
            None => Surface { albedo: base, gloss: 1.0, roughness: 0.0, pits: 0.0, tilt: (0.0, 0.0), skin: 0.0 },
        };
        if part.kind != PartKind::Column {
            return surface;
        }
        let surface = self.banded(surface, base, height, foot);
        match &self.marks {
            Some(marks) => marks.on_column(surface, base, i, (0.5 * (part.lo.x + part.hi.x), 0.5 * (part.lo.z + part.hi.z)), hit.pos, hit.normal, height, foot),
            None => surface,
        }
    }

    /// A coping, a hut's walls or its roof slab (`roof_parts`) at `hit`: the walls' material, along the face and up
    /// from the floor (a level face across it), each part its own stretch of it; the coping's precast a little
    /// lighter, a hut's door and louvre on their faces (`hut_face`).
    fn roof_part_surface(&self, part: &Part, i: usize, hit: &Hit, foot: f32) -> Surface {
        // (a clad wall's relief, its ribs, laps and sheets' tones, which a door or a louvre on it does not take)
        let mut relief = 1.0;
        let base = if part.kind == PartKind::Coping { self.wall * COPING_LIGHTER } else { self.wall };
        let (pos, n) = (hit.pos, hit.normal);
        let height = pos.y - self.min.y;
        let hut = self.huts.get(part.of as usize).filter(|_| part.kind == PartKind::Hut);
        // (a hut clad in painted sheet: its walls the sheet's, the ribs running up, each face its own stretch of it)
        let clad = hut.and_then(|hut| hut.cladding).filter(|_| n.y.abs() < 0.5);
        let surface = match (clad, self.wall_material) {
            (Some(paint), _) => {
                let along = if n.x.abs() > 0.5 { pos.z } else { pos.x };
                let weather = Weather { side: Side::Wall, seam_m: height, top_m: part.hi.y - pos.y, amount: self.wear, open_m: f32::INFINITY, mouths: [(f32::INFINITY, 0.0); 4], uneven: 0.0, look: (0.0, 0.0), dew: 0.0, rain: 0.0, barrel: None };
                let (surface, sheet) = room_material::cladding(paint, along + 3.7 * i as f32, height, foot, &weather, 0x2c1b_3c6du32.wrapping_mul(i as u32 + 11));
                relief = sheet;
                surface
            }
            (None, Some(material)) => {
                let level = n.y.abs() > 0.5;
                let along = if n.x.abs() > 0.5 { pos.z } else { pos.x };
                let (u, v) = if level { (pos.x, pos.z) } else { (along + 3.7 * i as f32, height) };
                let (seam_m, top_m) = if level { (f32::INFINITY, f32::INFINITY) } else { (height, part.hi.y - pos.y) };
                let weather = Weather { side: Side::Wall, seam_m, top_m, amount: self.wear, open_m: f32::INFINITY, mouths: [(f32::INFINITY, 0.0); 4], uneven: 0.0, look: (0.0, 0.0), dew: 0.0, rain: 0.0, barrel: None };
                room_material::surface(material, base, u, v, foot, &weather, 0x2c1b_3c6du32.wrapping_mul(i as u32 + 11))
            }
            (None, None) => Surface { albedo: base, gloss: 1.0, roughness: 0.0, pits: 0.0, tilt: (0.0, 0.0), skin: 0.0 },
        };
        match hut {
            Some(hut) if n.y.abs() < 0.5 => self.hut_face(surface, relief, hut, pos, n, foot),
            _ => surface,
        }
    }

    /// A hut's wall `surface` at `pos` facing `n`, with its door or its louvre where that face holds one: the door a
    /// painted steel leaf in its frame with a lever handle, the louvre galvanised blades over the dark inside in a
    /// frame, every edge filtered over the footprint `foot`. Both keep the wall's shade under them (its grime), not its
    /// relief: `relief` is the share of the wall's albedo its own pattern makes (a clad wall's ribs, laps and sheets'
    /// tones, `room_material::cladding`; 1 for a plain wall).
    fn hut_face(&self, surface: Surface, relief: f32, hut: &HutLook, pos: Vec3f, n: Vec3f, foot: f32) -> Surface {
        let along = vec3f(n.z.abs(), 0.0, n.x.abs());
        let v = pos.y - self.min.y;
        let shade = (luminance(surface.albedo) / (luminance(hut.cladding.unwrap_or(self.wall)) * relief).max(1.0e-3)).clamp(0.5, 1.2);
        let over = |a: Vec3f, b: Vec3f, k: f32| a + (b - a) * k;
        let mut albedo = surface.albedo;
        if n.dot(hut.door_out) > 0.5 {
            let du = (pos - hut.door_foot).dot(along);
            let [w, h] = ROOM_HUT_DOOR_M;
            let frame = stripe(du, 0.5 * w + DOOR_FRAME_M, foot) * stripe(v - 0.5 * (h + DOOR_FRAME_M), 0.5 * (h + DOOR_FRAME_M), foot);
            let leaf = stripe(du, 0.5 * w, foot) * stripe(v - 0.5 * h, 0.5 * h, foot);
            let handle = stripe(du - hut.latch * (0.5 * w - 0.12), 0.06, foot) * stripe(v - 1.05, 0.015, foot);
            albedo = over(albedo, DOOR_FRAME * shade, frame);
            albedo = over(albedo, DOOR_LEAF * shade, leaf);
            albedo = over(albedo, DOOR_HANDLE, handle);
        }
        if n.dot(hut.louvre_out) > 0.5 {
            let du = (pos - hut.louvre_foot).dot(along);
            let [w, h] = LOUVRE_M;
            let mid = hut.top - self.min.y - LOUVRE_TOP_M - 0.5 * h;
            let frame = stripe(du, 0.5 * w, foot) * stripe(v - mid, 0.5 * h, foot);
            let inner = stripe(du, 0.5 * w - LOUVRE_FRAME_M, foot) * stripe(v - mid, 0.5 * h - LOUVRE_FRAME_M, foot);
            // each pitch a blade's lit face over the dark inside under it, filtered over the footprint in pitches
            let (s, wf) = ((v - mid) / LOUVRE_PITCH_M, foot / LOUVRE_PITCH_M);
            let x = s - s.floor() - 0.5;
            let half = 0.5 * LOUVRE_BLADE_SHARE;
            let sharp = stripe(x, half, wf) + stripe(x - 1.0, half, wf) + stripe(x + 1.0, half, wf);
            let blade = sharp + (LOUVRE_BLADE_SHARE - sharp) * smooth(0.5, 1.0, wf);
            albedo = over(albedo, LOUVRE_FRAME * shade, frame);
            albedo = over(albedo, over(LOUVRE_INSIDE, LOUVRE_BLADE * shade, blade.clamp(0.0, 1.0)), inner);
        }
        Surface { albedo, ..surface }
    }

    /// `surface` (of colour `base`) `height` metres over the floor under the painted band (`RoomColumns::band_m`):
    /// below the band's top the paint, which keeps the surface's own shade (its relief and its grime: its albedo
    /// over its colour's), with a darker line a few centimetres wide where the paint ends; the edge filtered over
    /// the footprint `foot`.
    fn banded(&self, surface: Surface, base: Vec3f, height: f32, foot: f32) -> Surface {
        let Some((top, paint)) = self.band else { return surface };
        let w = foot.max(1.0e-4);
        let under = stripe(height - 0.5 * top, 0.5 * top, w);
        if !(under > 0.0) {
            return surface;
        }
        let shade = (luminance(surface.albedo) / luminance(base).max(1.0e-3)).clamp(0.3, 1.25);
        let line = 1.0 - 0.3 * stripe(height - (top - 0.02), 0.02, w);
        let painted = paint * (shade * line);
        Surface { albedo: surface.albedo + (painted - surface.albedo) * under, ..surface }
    }

    /// The floor, a wall or the ceiling at `pos` (a wall facing `normal`'s
    /// level part: a cove's, a reveal's own face) for a footprint `foot`:
    /// its material in its plane's own metres (a wall's up from the floor),
    /// worn by where it lies in the room, or its flat colour.
    fn side_surface(&self, side: Side, pos: Vec3f, normal: Vec3f, foot: f32) -> Surface {
        let (base, material) = match side {
            Side::Floor => (self.floor, self.floor_material),
            Side::Wall => (self.wall, self.wall_material),
            Side::Ceiling => (self.ceiling, self.ceiling_material),
        };
        let Some(material) = material else { return Surface { albedo: base, gloss: 1.0, roughness: 0.0, pits: 0.0, tilt: (0.0, 0.0), skin: 0.0 } };
        let (plane, (u, v)) = match side {
            Side::Floor => (FLOOR, (pos.x, pos.z)),
            // (an arched room's ceiling is its vault, in the strip's own metres)
            Side::Ceiling if self.arch.is_some() => (VAULT, self.uv(VAULT, pos)),
            Side::Ceiling => (CEILING, (pos.x, pos.z)),
            // a plain window's sill or head (level; a cove's normal never is this level on a wall): the wall it is cut
            // through (the one its point lies furthest beyond), u along that wall as on its face and v across its depth
            Side::Wall if normal.y.abs() > 0.99 => {
                let in_x = (self.min.x - pos.x).max(pos.x - self.max.x) > (self.min.z - pos.z).max(pos.z - self.max.z);
                let mid = (self.min + self.max) * 0.5;
                if in_x {
                    (if pos.x < mid.x { WEST } else { EAST }, (pos.z, pos.x))
                } else {
                    (if pos.z < mid.z { NORTH } else { SOUTH }, (pos.x, pos.z))
                }
            }
            Side::Wall => {
                let k = plane_of(vec3f(normal.x, 0.0, normal.z));
                let (u, _) = plane_uv(k, pos);
                (k, (u, pos.y - self.min.y))
            }
        };
        // the camera's look at a wall's point (the camera stands at the origin), along its u (x or z, as `plane_uv`) and
        // up, per unit toward the wall
        let look = match side {
            Side::Wall if normal.y.abs() <= 0.99 && self.uneven > 0.0 => {
                let n = plane_normal(plane);
                let toward = -pos.dot(n);
                if toward > 0.0 {
                    let along = if n.x != 0.0 { -pos.z } else { -pos.x };
                    (along / toward.max(0.05 * pos.length()), -pos.y / toward.max(0.05 * pos.length()))
                } else {
                    (0.0, 0.0)
                }
            }
            // (a vault's panels: along it (z) and round it (its s), per unit toward it along its normal there)
            Side::Ceiling if self.uneven > 0.0 => match &self.arch {
                Some(arch) => {
                    let n = arch.normal(v);
                    let toward = -(pos.x * n.x + pos.y * n.y);
                    if toward > 0.0 {
                        let round = -(pos.x * -n.y + pos.y * n.x);
                        (-pos.z / toward.max(0.05 * pos.length()), round / toward.max(0.05 * pos.length()))
                    } else {
                        (0.0, 0.0)
                    }
                }
                None => (0.0, 0.0),
            },
            _ => (0.0, 0.0),
        };
        // the distance to the nearest closed wall (on the floor and the ceiling, which have no top: infinitely far), or
        // up from the floor and down from the ceiling (on a wall)
        let (seam_m, top_m) = match side {
            // (under a vault a wall's top is the springing, an end's the outline over the point)
            Side::Wall if self.arch.is_some() => (pos.y - self.min.y, self.roof_y(pos.x) - pos.y),
            // (a parapet's top is the wall's: its streaks run down from there)
            Side::Wall => (pos.y - self.min.y, self.parapet.unwrap_or(self.max.y) - pos.y),
            // (the vault meets the side walls along its edges, s = 0 and its length)
            Side::Ceiling if self.arch.is_some() => {
                let length = self.arch.as_ref().map_or(0.0, |arch| arch.length());
                let gaps = [(WEST, v), (EAST, length - v), (NORTH, pos.z - self.min.z), (SOUTH, self.max.z - pos.z)];
                (gaps.iter().filter(|(k, _)| !self.open[*k]).map(|(_, g)| *g).fold(f32::INFINITY, f32::min).max(0.0), f32::INFINITY)
            }
            _ => {
                let gaps = [(WEST, pos.x - self.min.x), (EAST, self.max.x - pos.x), (NORTH, pos.z - self.min.z), (SOUTH, self.max.z - pos.z)];
                (gaps.iter().filter(|(k, _)| !self.open[*k]).map(|(_, g)| *g).fold(f32::INFINITY, f32::min).max(0.0), f32::INFINITY)
            }
        };
        // the open walls (mouths), each's distance and the point's place along its edge, and the nearest, for the leaks
        let mouths = [(WEST, pos.x - self.min.x, pos.z), (EAST, self.max.x - pos.x, pos.z), (NORTH, pos.z - self.min.z, pos.x), (SOUTH, self.max.z - pos.z, pos.x)]
            .map(|(k, g, along)| if self.open[k] { (g.max(0.0), along) } else { (f32::INFINITY, along) });
        let open_m = mouths.iter().map(|m| m.0).fold(f32::INFINITY, f32::min);
        let dew = if side == Side::Floor { self.dew } else { 0.0 };
        let rain = if side == Side::Floor && self.open[CEILING] { self.puddles } else { 0.0 };
        // (panels out of true on the walls and a vault; a flat ceiling's and a floor's stay true)
        let uneven = match side {
            Side::Wall => self.uneven,
            Side::Ceiling if self.arch.is_some() => self.uneven,
            _ => 0.0,
        };
        // (an arched room's vault and side walls are a barrel's: how far down from its crown along the lining the point
        // lies, where the springing is, and which half it is in)
        let barrel = match (&self.arch, side) {
            (Some(arch), Side::Ceiling) => {
                let half = 0.5 * arch.length();
                Some(((v - half).abs(), half, if v < half { -1.0 } else { 1.0 }))
            }
            (Some(arch), Side::Wall) if matches!(plane, WEST | EAST) => {
                let half = 0.5 * arch.length();
                Some((half + top_m.max(0.0), half, if plane == WEST { -1.0 } else { 1.0 }))
            }
            _ => None,
        };
        let weather = Weather { side, seam_m, top_m, amount: self.wear, open_m, mouths, uneven, look, dew, rain, barrel };
        // (a cast lining in one piece round an arched room, a tunnel's: its clean band low on the walls and its sooty
        // vault grade into each other over a band either side of the springing, its upper edge where the washing
        // brushes stopped, wandering along the tunnel; never a step on the springing itself, where the lining turns
        // smoothly on and a step of colour reads as a painted seam)
        let base = match barrel {
            Some((fall, springing, side)) if material == RoomMaterial::FormConcrete && self.wall_material == self.ceiling_material => {
                let up = springing - fall;
                let reach = 0.3 + 0.35 * gn(pos.z / 4.0, 7.0 * side, LINING_SEED) + 0.12 * gn(pos.z / 0.9, 3.0 * side, LINING_SEED ^ 1);
                let t = smooth(reach - 1.2, reach + 1.6, up);
                self.wall + (self.ceiling - self.wall) * t
            }
            _ => base,
        };
        let surface = room_material::surface(material, base, u, v, foot, &weather, 0x9e37_79b9u32.wrapping_mul(plane as u32 + 1));
        match side {
            // (an arched room's hangar slab; a car park's bays)
            Side::Floor => {
                let floor = self.oiled(surface, pos, foot);
                let floor = match &self.bays {
                    Some(bays) => bays.on_floor(floor, base, pos, foot),
                    None => floor,
                };
                let floor = self.helipads.iter().fold(floor, |floor, pad| pad.on_floor(floor, base, pos, foot));
                if self.slab.is_some() { self.hangar_floor(floor, pos, foot) } else { floor }
            }
            _ => surface,
        }
    }

    /// An arched room's hangar slab (`slab`) `surface` at `pos`, seen at a footprint `foot`, worn as `wear` says: saw-cut
    /// joints its spacing apart filled with dark grit, a little of it spread either side; broad stains of oil and
    /// rubber (darker, the oil glossier) and, along the room from its end doors over the middle the wheels use, long
    /// faint tyre streaks (duller).
    fn hangar_floor(&self, surface: Surface, pos: Vec3f, foot: f32) -> Surface {
        let (a, joints) = (self.wear, self.slab.unwrap_or(1.0));
        let (x, z) = (pos.x - 0.5 * (self.min.x + self.max.x), pos.z - self.min.z);
        let off = |v: f32| (v / joints - (v / joints).round()).abs() * joints;
        let near = off(x).min(off(z));
        let joint = edge(near - 0.006, foot, joints, 0.024 / joints);
        let half = 0.5 * (self.max.x - self.min.x);
        let grit = (1.0 - smooth(0.0, 0.06 + 0.1 * a, near)) * (0.5 + 0.5 * smooth(-0.3, 0.3, gl(x + z, 0.0, 0.7, foot, HANGAR_SEED)));
        let stain = smooth(-0.05, 0.4, fbm(x, z, 4.0, 4, foot, HANGAR_SEED ^ 1) + 0.25 * a - 0.15);
        let oil = smooth(0.25, 0.5, fbm(x, z, 1.5, 4, foot, HANGAR_SEED ^ 2) + 0.2 * a - 0.1);
        let tyre = smooth(0.45, 0.8, gl(x, z * 0.05, 0.35, foot, HANGAR_SEED ^ 3) + 0.5 * gl(x, z * 0.1, 1.2, foot, HANGAR_SEED ^ 4)) * (1.0 - smooth(HANGAR_TYRES.0 * half, HANGAR_TYRES.1 * half, x.abs())) * a;
        // fine grime ground into the slab in drifts a few decimetres across, and short dark scuffs every way (a
        // trolley's wheel, a dragged chock), each a stretched blot turned by its cell
        let fine = smooth(-0.1, 0.45, fbm(x, z, 0.35, 3, foot, HANGAR_SEED ^ 5) + 0.3 * fbm(x, z, 2.5, 2, foot, HANGAR_SEED ^ 6));
        let turn = 1.7 * gl(x, z, 3.0, foot, HANGAR_SEED ^ 7);
        let (sx, sz) = (x * turn.cos() + z * turn.sin(), z * turn.cos() - x * turn.sin());
        let scuff = smooth(0.55, 0.8, gl(sx * 0.35, sz * 2.5, 0.4, foot, HANGAR_SEED ^ 8)) * smooth(0.0, 0.4, gl(x, z, 1.5, foot, HANGAR_SEED ^ 9));
        let shade = (1.0 - 0.6 * joint) * (1.0 - 0.18 * a * grit) * (1.0 - 0.4 * stain) * (1.0 - 0.35 * a * oil) * (1.0 - 0.14 * tyre) * (1.0 - 0.3 * a * fine) * (1.0 - 0.35 * a * scuff);
        let gloss = surface.gloss * (1.0 - 0.6 * joint) * (1.0 + 0.4 * a * oil) * (1.0 - 0.4 * tyre);
        Surface { albedo: surface.albedo * shade, gloss, roughness: surface.roughness + 0.1 * tyre, pits: surface.pits, tilt: surface.tilt, skin: surface.skin }
    }

    /// A parking deck's floor `surface` at `pos` under its oil stains and tyre tracks (`stalls`): darker, the core
    /// almost black with a faint sheen, the spread a little warm and matt, the tracks dark and dull.
    fn oiled(&self, surface: Surface, pos: Vec3f, foot: f32) -> Surface {
        let (core, spread, tracks) = self.oil(pos, foot);
        if !(spread > 0.0 || core > 0.0 || tracks > 0.0) {
            return surface;
        }
        let tint = vec3f(1.0, 1.0 - 0.04 * spread, 1.0 - 0.1 * spread);
        let shade = (1.0 - OIL_CORE * core) * (1.0 - OIL_SPREAD * spread) * (1.0 - OIL_TRACKS.0 * tracks);
        let albedo = vec3f(surface.albedo.x * tint.x, surface.albedo.y * tint.y, surface.albedo.z * tint.z) * shade;
        // (the spread soaked in is matt; the core keeps a little of the sheen, fresh oil's)
        let gloss = surface.gloss * (1.0 - OIL_MATT.0 * (spread * (1.0 - core)).min(1.0)) * (1.0 - OIL_MATT.1 * core) * (1.0 - OIL_TRACKS.1 * tracks);
        Surface { albedo, gloss, ..surface }
    }

    /// How a parking deck's slab lies under its standing water (`room_material::pooled`), in the puddles' own frame
    /// (metres from the room's least corner): its column grid (`stalls`) and its floor's saw joints (polished
    /// concrete's, 4 m apart on the camera's lines; none for another floor); None in any other room.
    fn slab_lie(&self) -> Option<room_material::SlabLie> {
        let (mid, bx, bz) = self.stalls?;
        let joints = if self.floor_material == Some(room_material::RoomMaterial::PolishedConcrete) { Some((4.0, -self.min.x, -self.min.z)) } else { None };
        Some(room_material::SlabLie { columns: (mid.x - self.min.x + 0.5 * bx, mid.z - self.min.z + 0.5 * bz, bx, bz), joints })
    }

    /// The oil stains at `pos` on a parking deck's floor (`room_material::oil_stains`), as deep as its wear has made
    /// them (`OIL_FULL_WEAR`): (core, spread, tyre tracks); none elsewhere.
    fn oil(&self, pos: Vec3f, foot: f32) -> (f32, f32, f32) {
        let Some((mid, bx, bz)) = self.stalls else { return (0.0, 0.0, 0.0) };
        // (everything the stains depend on: the point and its footprint, the deck and its wear)
        let key = (pos, foot, mid, vec3f(bx, bz, self.wear));
        let (last, stains) = OIL_AT.with(|c| c.get());
        if last == key {
            return stains;
        }
        let (core, spread, tracks) = room_material::oil_stains(pos.x - mid.x, pos.z - mid.z, (bx, bz), foot, OIL_SEED);
        let age = smooth(0.0, OIL_FULL_WEAR, self.wear);
        let stains = (core * age, spread * age, tracks * age);
        OIL_AT.with(|c| c.set((key, stains)));
        stains
    }

    /// The footprint, metres, of a lookup `texel` radians wide (a 2048 wide
    /// map's for a point lookup) on `hit`, `reach` metres along the view `d`:
    /// stretched along the view as the surface turns away from it.
    fn foot(hit: &Hit, d: Vec3f, reach: f32, texel: f32) -> f32 {
        let texel = if texel > 0.0 { texel } else { LINE_FOOT };
        (texel * reach / hit.normal.dot(d).abs().max(0.05)).min(100.0)
    }

    /// The gloss and roughness of the up face `hit` meets: the floor's (`gloss_at`); a solid part's top (a coping, a
    /// hut's roof) under an open ceiling the floor's own, the weather that wets the deck lying on it alike, and under a
    /// closed one none (a floor's polish is its own, never a part's); any other the floor's own, as before.
    fn gloss_of(&self, hit: &Hit) -> (f32, f32) {
        if hit.plane == Some(FLOOR) {
            self.gloss_at(hit.pos)
        } else if hit.part.is_some_and(|i| i as usize >= self.parts.len()) {
            // (a roof's plant: weathered paint and galvanised steel, a faint sheen of their own, never the deck's)
            (PLANT_GLOSS, PLANT_ROUGHNESS)
        } else if hit.part.is_some() && !self.open[CEILING] {
            (0.0, self.roughness)
        } else {
            (self.gloss, self.roughness)
        }
    }

    /// The floor's gloss and roughness at floor point `pos`: the ground's where the room stands on it.
    fn gloss_at(&self, pos: Vec3f) -> (f32, f32) {
        match self.floor_ground() {
            Some(ground) => {
                let g = (ground.at)(pos);
                (g.gloss, g.roughness)
            }
            None => (self.gloss, self.roughness),
        }
    }

    /// The outside's light on a surface at `x` facing `n`: each opening's
    /// (`Opening::on`), and each disc's where a ray toward it leaves through an open wall.
    /// In a styled window's opening (its reveal, its frames, a door's leaf)
    /// the window's own opening lights it from its glass, deeper in the wall
    /// (so a frame's face toward the room takes none of it), and the sun
    /// reaches it only through that glass (`reaches_out`).
    fn daylight_on(&self, x: Vec3f, n: Vec3f) -> Vec3f {
        let recess = if self.styled {
            let near = self.near_walls(x, x, |r| r.recess);
            self.real.iter().find(|w| near[w.plane] && w.styled.as_ref().is_some_and(|s| s.in_recess(w.local(x))))
        } else {
            None
        };
        // (on a roof's deck, the sky its plant hides from the point: the dark at the foot of each piece and under it; on
        // the deck alone, which lies under every piece's faces, so no face below a point's horizon counts as hiding sky)
        let keep = if self.plant.parts.is_empty() || n.y < 0.99 || x.y > self.min.y + 1.0e-3 { 1.0 } else { 1.0 - self.plant_hides_sky(x) };
        let mut e = Vec3f::default();
        for (i, (opening, radiance)) in self.windows.iter().enumerate() {
            // (a face turned up takes the sky's half, one turned down the ground's)
            let radiance = &match self.window_halves.get(i) {
                Some(&(over, _)) if n.y >= 0.0 => *radiance + (over - *radiance) * n.y,
                Some(&(_, under)) => *radiance + (under - *radiance) * -n.y,
                None => *radiance,
            };
            match recess.and_then(|w| w.styled.as_ref().map(|s| (w, s))) {
                Some((w, styled)) if (opening.center - w.center).length() < 1.0e-5 && opening.normal.dot(plane_normal(w.plane)) > 0.99 => {
                    let glass = Opening { center: w.center + w.out * styled.glass_w, ..*opening };
                    e += *radiance * glass.on(x, n) * keep;
                }
                _ => e += *radiance * opening.on(x, n) * keep,
            }
        }
        for sun in &self.daylight {
            let facing = n.dot(sun.dir);
            if !(facing > 0.0) {
                continue;
            }
            if self.reaches_out(x + n * 1.0e-3, sun.dir, recess) {
                e += sun.irradiance * facing;
            }
        }
        e
    }

    /// A ray from `x` along `dir` leaves the room through an opening: from a
    /// styled window's opening (`recess`), out through its glass, or back
    /// into the room past its reveal and on out through another.
    fn reaches_out(&self, x: Vec3f, dir: Vec3f, recess: Option<&RealWindow>) -> bool {
        let Some((w, styled)) = recess.and_then(|w| w.styled.as_ref().map(|s| (w, s))) else {
            // (a roof's plant's thick rods, its mast's legs and a tank's, throw the sun's shadow as its bodies do)
            return self.cast(x, dir).is_some_and(|hit| hit.open) && !self.plant_rods_block(x, dir, f32::INFINITY);
        };
        let (o, d) = (w.local(x), w.local_dir(dir));
        if !(o.z > 0.0) {
            // on the wall's room face (an arched head's corners, a door's lining): as anywhere in the room
            return self.cast(x, dir).is_some_and(|hit| hit.open);
        }
        if d.z > 1.0e-6 {
            return matches!(styled.trace(o, d, 0.0).map(|m| m.met), Some(Met::Glass(_) | Met::Open));
        }
        if !(d.z < -1.0e-6) {
            return false;
        }
        let at = x + dir * (o.z / -d.z);
        let face = w.local(at);
        styled.opens_at(vec2f(face.x, face.y)) && self.cast(at + dir * 1.0e-4, dir).is_some_and(|hit| hit.open)
    }

    /// The irradiance at `x` on a surface facing `n`: every light's, through
    /// its beam (`beam(entry, toward the light)`), the daylight's and the room's bounce.
    fn irradiance(&self, x: Vec3f, n: Vec3f, beam: &dyn Fn(usize, Vec3f) -> f32) -> Vec3f {
        self.irradiance_at(x, n, beam, None)
    }

    /// [`Self::irradiance`], the ground's lamps' ways out of the room from `x` kept in `ways` (`lamps_in`) for the
    /// faces of other normals at the same point.
    fn irradiance_at(&self, x: Vec3f, n: Vec3f, beam: &dyn Fn(usize, Vec3f) -> f32, ways: Option<&std::cell::RefCell<(Vec3f, Vec<(Vec3f, bool)>)>>) -> Vec3f {
        let mut e = self.ambient;
        for l in &self.lights {
            e += lit_by(l, x, n, beam);
        }
        if !self.daylight.is_empty() || !self.windows.is_empty() {
            e += self.daylight_on(x, n);
        }
        if let Some(lamps) = self.ground.as_ref().and_then(|g| g.lamps.as_deref()) {
            e += self.lamps_in(lamps, x, n, ways);
        }
        e
    }

    /// The ground's lamps outside the room (`Ground::lamps`) on a face at `x` facing `n`: those whose way from `x` leaves
    /// the room through an opening, so a street lamp's light reaches in under a bridge's deck as far as its edge lets
    /// it, at the low angle it comes in at, and the walls and the deck keep it off the rest.
    /// `ways` holds each lamp's way out once it is cast, from the first point it is asked at, for every other point and
    /// normal of the same lookup (the guardrail's faces under one texel lie centimetres apart, the lamps metres off:
    /// their cut is soft over the texel as it is over a grid's cell).
    fn lamps_in(&self, lamps: &(dyn Fn(Vec3f, Vec3f, &dyn Fn(Vec3f) -> bool) -> Vec3f + Send + Sync), x: Vec3f, n: Vec3f, ways: Option<&std::cell::RefCell<(Vec3f, Vec<(Vec3f, bool)>)>>) -> Vec3f {
        // (off the face, and inside the box: a grid's node on a mouth's edge sees out through it)
        let inside = |p: Vec3f| vec3f(p.x.clamp(self.min.x + 1.0e-3, self.max.x - 1.0e-3), p.y.clamp(self.min.y + 1.0e-3, self.max.y - 1.0e-3), p.z.clamp(self.min.z + 1.0e-3, self.max.z - 1.0e-3));
        let o = inside(x + n * 1.0e-3);
        let way_out = |o: Vec3f, head: Vec3f| {
            let to = head - o;
            let reach = to.length();
            self.cast_built(o, to * (1.0 / reach.max(1.0e-6)), 0.0).is_some_and(|hit| hit.open && hit.t < reach)
        };
        let Some(ways) = ways else { return lamps(x, n, &|head| way_out(o, head)) };
        lamps(x, n, &|head| {
            let mut ways = ways.borrow_mut();
            if ways.0.x.is_nan() {
                ways.0 = x;
            }
            if let Some(&(_, out)) = ways.1.iter().find(|w| w.0 == head) {
                return out;
            }
            // (cast from the lookup's first point itself, lifted off no face: the same way for every normal there)
            let out = way_out(inside(ways.0), head);
            ways.1.push((head, out));
            out
        })
    }

    /// The irradiance at `x` on a face of normal `n` (unit) from the room's
    /// bounce, its daylight, the ground's lamps outside (`lamps_in`) and
    /// every light whose entry `apart` does not name, their beams unshaped:
    /// what lights a model standing in the room besides its own light
    /// (light_model_candle.rs).
    pub fn irradiance_apart(&self, x: Vec3f, n: Vec3f, apart: &dyn Fn(usize) -> bool) -> Vec3f {
        let mut e = self.ambient;
        for l in &self.lights {
            if !apart(l.entry) {
                e += light_on(l, x, n);
            }
        }
        if !self.daylight.is_empty() || !self.windows.is_empty() {
            e += self.daylight_on(x, n);
        }
        if let Some(lamps) = self.ground.as_ref().and_then(|g| g.lamps.as_deref()) {
            e += self.lamps_in(lamps, x, n, None);
        }
        e
    }

    /// [`Self::irradiance`] on the surface at `hit`: on a plane with a grid
    /// the smooth lights' part is read from it, the ground's lamps' with it.
    fn surface_irradiance(&self, hit: &Hit, beam: &dyn Fn(usize, Vec3f) -> f32) -> Vec3f {
        let Some((k, grid)) = hit.plane.and_then(|k| self.grids[k].as_ref().map(|grid| (k, grid))) else {
            let e = self.irradiance(hit.pos, hit.normal, beam);
            return self.stands_shade(hit, self.plant_shadows(hit, e, beam));
        };
        let (u, v) = self.uv(k, hit.pos);
        let mut e = self.ambient + self.grid_sample(k, grid, u, v, hit.pos);
        for &i in &self.shaped {
            e += lit_by(&self.lights[i], hit.pos, hit.normal, beam);
        }
        if !self.daylight.is_empty() || !self.windows.is_empty() {
            e += self.daylight_on(hit.pos, hit.normal);
        }
        self.stands_shade(hit, self.plant_shadows(hit, e, beam))
    }

    /// The irradiance `e` on the surface at `hit` less what the lights' 3D stands and their heads keep off it where it
    /// is the floor or a cove's foot (`Standing::shaded`); `e` itself anywhere else and in a room without them.
    fn stands_shade(&self, hit: &Hit, e: Vec3f) -> Vec3f {
        let Some(standing) = &self.standing else { return e };
        if hit.plane == Some(FLOOR) {
            return standing.shaded(hit.pos, e);
        }
        // (on a cove's foot as over the floor, fading out over its upper half: a shadow cut off on the wall over it
        // would be a line)
        let rise = hit.pos.y - self.min.y;
        if hit.plane.is_none() && hit.part.is_none() && rise < self.cove {
            let keep = 1.0 - smooth(0.5 * self.cove, self.cove, rise);
            return e * (1.0 - keep) + standing.shaded(hit.pos, e) * keep;
        }
        e
    }

    /// Puts the lights standing on 3D stands on the floor in (light_model.rs `FloorSolid`): bakes their shadows on it
    /// under the room's lights through their beams (`beam(entry, toward the light)`) and its bounce, and on a glossy
    /// floor their image in its mirror for the map's texel the mirror was built for (`with_mirror`, put in first);
    /// `run(n, row)` runs rows 0..n (room_standing.rs). The room as it was without any.
    pub fn with_floor_solids(mut self, solids: Vec<FloorSolid>, beam: &(dyn Fn(usize, Vec3f) -> f32 + Sync), run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Room {
        let glossy = self.gloss > 0.0 || self.floor_ground().is_some() || self.puddles > 0.0;
        // (the floor over (x, z), or over a cove's foot the cove, met from over the cove's top)
        let up = vec3f(0.0, 1.0, 0.0);
        let surface = |x: f32, z: f32| {
            let flat = (vec3f(x, self.min.y, z), up);
            if !(self.cove > 0.0) {
                return flat;
            }
            match self.cast(vec3f(x, self.min.y + self.cove + 0.01, z), -up) {
                Some(hit) if hit.plane.is_none() && !hit.open && hit.part.is_none() => (hit.pos, hit.normal),
                _ => flat,
            }
        };
        let started = std::time::Instant::now();
        self.standing = Standing::new(solids, &self.lights, self.ambient, (self.min, self.max), glossy, self.texel, &surface, beam, run);
        log!("hdri room: {:?} baked in {:.1} ms", self.standing, started.elapsed().as_secs_f64() * 1.0e3);
        self
    }

    /// The irradiance `e` on the surface at `hit` less the lights a roof's plant stands in the way of (its shadows on
    /// the deck, on the parapet behind it and on its own pieces); `e` itself in any room without plant. A light that
    /// does not reach the point costs no cast.
    fn plant_shadows(&self, hit: &Hit, mut e: Vec3f, beam: &dyn Fn(usize, Vec3f) -> f32) -> Vec3f {
        if self.plant.parts.is_empty() {
            return e;
        }
        for l in &self.lights {
            let lost = if l.shaped_beam { lit_by(l, hit.pos, hit.normal, beam) } else { light_on(l, hit.pos, hit.normal) };
            if (lost.x > 0.0 || lost.y > 0.0 || lost.z > 0.0) && self.plant_shades(hit.pos + hit.normal * 1.0e-3, l.pos) {
                e = vec3f((e.x - lost.x).max(0.0), (e.y - lost.y).max(0.0), (e.z - lost.z).max(0.0));
            }
        }
        e
    }

    /// Plane `k`'s `grid` at (u, v), the point `x`: the blend of its four
    /// nodes round it, in a cell a light's cut crosses that light exactly,
    /// and the lights apart from the grid exactly.
    fn grid_sample(&self, k: usize, grid: &PlaneGrid, u: f32, v: f32, x: Vec3f) -> Vec3f {
        let fu = ((u - grid.u0) / grid.step).max(0.0).min((grid.nu - 1) as f32);
        let fv = ((v - grid.v0) / grid.step).max(0.0).min((grid.nv - 1) as f32);
        let (i, j) = ((fu as usize).min(grid.nu - 2), (fv as usize).min(grid.nv - 2));
        let (tu, tv) = (fu - i as f32, fv - j as f32);
        let blend = |at: &dyn Fn(usize, usize) -> Vec3f| {
            let top = at(i, j) + (at(i + 1, j) - at(i, j)) * tu;
            let bottom = at(i, j + 1) + (at(i + 1, j + 1) - at(i, j + 1)) * tu;
            top + (bottom - top) * tv
        };
        let mut e = blend(&|i, j| grid.values[j * grid.nu + i]);
        // (the vault's normal is the point's own, and each node's its row's)
        let normal = if k == VAULT { self.vault_normal(v) } else { plane_normal(k) };
        let node_normal = |j: usize| if k == VAULT { self.vault_normal(grid.v0 + j as f32 * grid.step) } else { normal };
        if !grid.kink_start.is_empty() {
            let cell = j * (grid.nu - 1) + i;
            for &l in &grid.kinked[grid.kink_start[cell] as usize..grid.kink_start[cell + 1] as usize] {
                let light = &self.lights[l as usize];
                let node = |i: usize, j: usize| light_on(light, self.plane_point(k, grid.u0 + i as f32 * grid.step, grid.v0 + j as f32 * grid.step), node_normal(j));
                e = e - blend(&node) + light_on(light, x, normal);
            }
        }
        if !grid.apart.is_empty() {
            for &l in &grid.apart {
                e += light_on(&self.lights[l as usize], x, normal);
            }
        }
        e
    }

    /// What a diffuse surface at `hit` sends back, seen at a footprint `foot` metres across.
    fn diffuse(&self, hit: &Hit, foot: f32, beam: &dyn Fn(usize, Vec3f) -> f32) -> Vec3f {
        let c = self.diffuse_of(hit, self.surface(hit, foot).albedo, beam);
        // (an arched room's skylights shine in the floor's image of the vault)
        if self.skylights.is_some() { self.skylit(hit, foot, self.purlin_cover(hit, foot).0, c) } else { c }
    }

    /// [`Self::surface_irradiance`] on a face at `hit` turned off its plane by `slope` (its rise per metre along the
    /// plane's u and v: a brick barrel's relief, `room_material::barrel_brick`): the daylight in through the openings
    /// and the shaped lights on the normal the slope turns it to, the smooth lights' grid by what the room's lights give
    /// on that normal over what they give on the plane's (the bounce stays as it is). So a proud brick's edge toward a
    /// mouth or a lamp catches the light and its other side falls dark, at no more casts than the plane's own light.
    fn relief_irradiance(&self, hit: &Hit, beam: &dyn Fn(usize, Vec3f) -> f32, slope: (f32, f32)) -> Vec3f {
        let n = hit.normal;
        // (the plane's u and v directions: the vault's along it and round it from the west springing, as `uv`)
        let (tu, tv) = match hit.plane {
            Some(VAULT) => (vec3f(0.0, 0.0, 1.0), vec3f(-n.y, n.x, 0.0)),
            Some(WEST | EAST) => (vec3f(0.0, 0.0, 1.0), vec3f(0.0, 1.0, 0.0)),
            Some(FLOOR | CEILING) => (vec3f(1.0, 0.0, 0.0), vec3f(0.0, 0.0, 1.0)),
            _ => (vec3f(1.0, 0.0, 0.0), vec3f(0.0, 1.0, 0.0)),
        };
        let turned = (n - tu * slope.0 - tv * slope.1).normalize();
        let Some((k, grid)) = hit.plane.and_then(|k| self.grids[k].as_ref().map(|grid| (k, grid))) else {
            let e = self.irradiance(hit.pos, turned, beam);
            return self.stands_shade(hit, self.plant_shadows(hit, e, beam));
        };
        let (u, v) = self.uv(k, hit.pos);
        let (mut flat, mut bent) = (0.0, 0.0);
        for l in &self.lights {
            let (a, b) = (light_on(l, hit.pos, n), light_on(l, hit.pos, turned));
            flat += a.x + a.y + a.z;
            bent += b.x + b.y + b.z;
        }
        let lights = self.grid_sample(k, grid, u, v, hit.pos) * if flat > 0.0 { (bent / flat).min(2.0) } else { 1.0 };
        let mut e = self.ambient + lights;
        for &i in &self.shaped {
            e += lit_by(&self.lights[i], hit.pos, turned, beam);
        }
        if !self.daylight.is_empty() || !self.windows.is_empty() {
            e += self.daylight_on(hit.pos, turned);
        }
        self.stands_shade(hit, self.plant_shadows(hit, e, beam))
    }

    /// What a diffuse surface at `hit` of `albedo` sends back.
    fn diffuse_of(&self, hit: &Hit, albedo: Vec3f, beam: &dyn Fn(usize, Vec3f) -> f32) -> Vec3f {
        mul(albedo, self.surface_irradiance(hit, beam)) * std::f32::consts::FRAC_1_PI
    }

    /// The room along `d` from the camera (unit, map frame), with stands and
    /// the grid over it. `sky(d)` is the environment outside, seen through an
    /// open wall (and in the floor's mirror of one); `light(k, d, foot)` is
    /// the mirror's light `k` alone along `d` for a footprint `foot` radians
    /// wide, as `with_mirror` was handed it. `texel` is the lookup's texel
    /// (radians, 0 for a point): the floor's mirror filters over it, or over
    /// the texel the mirror was built for where that is wider. So a preview
    /// narrower than the map the mirror was built for filters its pixels over
    /// their own texel, as a pattern's lookup does, from the same room.
    ///
    /// `veil(d, t)`, where it is given, is what the weather leaves of a colour seen `t` metres off along `d` (a fog the
    /// eye stands in, `Weather::veils_near`; `Veil`): each surface is seen through it over its own distance, and what the
    /// floor mirrors over the mirrored ray's, worked out once for the floor's states that share that ray (the sky
    /// through an opening is the outside's, veiled already).
    pub fn radiance(&self, d: Vec3f, texel: f32, beam: &dyn Fn(usize, Vec3f) -> f32, sky: &dyn Fn(Vec3f) -> Vec3f, light: &dyn Fn(usize, Vec3f, f32) -> Vec3f, veil: Option<&Veil<'_>>) -> Vec3f {
        // A solid part's silhouette (a column's, a beam's) is a hard edge between two surfaces lit apart: a texel
        // it crosses is the mean of four looks spread over the texel, so the edge never steps.
        // So is an arched room's ends' outline (`near_arch_end`), and every room's creases where two of its planes meet
        // and its openings' and windows' edges (`near_crease`).
        // An arched room's open end is the map's sharpest edge, the lining against the sky many times brighter round a
        // curve: there a sliver of sky a quarter texel wide already outshines the lining, so four looks over the
        // texel's middle (which miss it) and a test that passes only texels centred within half a footprint (which
        // misses the one beside) step the curve a texel at a time. And even a texel that is the exact mean of its own
        // square (a box one texel wide) steps there when the map is looked at magnified: the sky is 15 to 25 times the
        // lining, so a tenth of it already shows near white, and the visible edge follows the texels' sides (round 3,
        // r3/synth_edge.png: an exact box filter steps as the export did, a tent two texels wide does not). Every texel
        // whose tent the outline crosses is the mean of looks spread as a tent four texels wide round it
        // (`OPEN_END_LOOKS`, `near_open_arch_end`), as a photograph's edge is graded over two or three pixels.
        if texel > 0.0 && self.near_open_arch_end(d, texel) {
            let u = perpendicular(d);
            let v = Vec3f::cross(d, u);
            let mut sum = Vec3f::default();
            for a in OPEN_END_LOOKS {
                for b in OPEN_END_LOOKS {
                    sum += self.radiance_along((d + u * (a * texel) + v * (b * texel)).normalize(), texel, beam, sky, light, veil);
                }
            }
            return sum * (1.0 / (OPEN_END_LOOKS.len() * OPEN_END_LOOKS.len()) as f32);
        }
        // (the look's own cast serves both the crease's test and the look itself where it needs no smoothing)
        let smooth = texel > 0.0 && (self.near_part_edge(d, texel) || self.near_arch_end(d, texel));
        let hit = if smooth { None } else { self.cast_seen(Vec3f::default(), d, texel) };
        if smooth || (texel > 0.0 && hit.as_ref().is_some_and(|hit| self.near_crease(hit, d, texel))) {
            let u = perpendicular(d);
            let v = Vec3f::cross(d, u);
            let q = 0.25 * texel;
            let mut sum = Vec3f::default();
            for (a, b) in [(-q, -q), (q, -q), (-q, q), (q, q)] {
                sum += self.radiance_along((d + u * a + v * b).normalize(), texel, beam, sky, light, veil);
            }
            return self.over_helipads(d, texel, sum * 0.25, beam, veil);
        }
        let c = match hit {
            Some(hit) => self.radiance_of(hit, d, texel, beam, sky, light, veil),
            None => Vec3f::default(),
        };
        self.over_helipads(d, texel, c, beam, veil)
    }

    /// The helipads' lights as their lights are seen (`with_night`): `lit` 0 by day, 1 after dusk; `frame` the share
    /// of the night's full adaptation the sky is lifted by (`RunwayLights::set_frame`, 1 at night); `halo` the level of
    /// their glow in the night air and `visibility` the night air's (m), the outside floor's street lamps' own
    /// (`floor::FloorModel::lamp_halo`, NIGHT_VISIBILITY_M over its haze). Nothing changes in a room without helipads.
    pub fn with_night(mut self, lit: f32, frame: f32, halo: f32, visibility: f32) -> Room {
        for pad in &mut self.helipads {
            pad.lights.set_frame(frame);
        }
        self.helipad_night = (lit.clamp(0.0, 1.0), halo.max(0.0), visibility.max(1.0));
        self
    }

    /// The helipads' lights over `c` along `d` for a lookup `texel` radians wide (runway.rs `RunwayLights::seen`): their
    /// globes and stalks by day, their lenses and a little bloom after dusk; their fittings lit by the room's light at
    /// the pad (its irradiance on six faces there, taken once a lookup). Hidden where the room's cast meets a part
    /// (the plant, a hut) nearer than the deck's lights' band along the look; seen through `veil` (`radiance`'s) over
    /// their own distance. Without helipads: `c`.
    fn over_helipads(&self, d: Vec3f, texel: f32, c: Vec3f, beam: &dyn Fn(usize, Vec3f) -> f32, veil: Option<&Veil<'_>>) -> Vec3f {
        if self.helipads.is_empty() {
            return c;
        }
        let (lit, halo, visibility) = self.helipad_night;
        let mut c = c;
        for pad in &self.helipads {
            let at = pad.centre() + vec3f(0.0, 0.3, 0.0);
            let cube: std::cell::OnceCell<[Vec3f; 6]> = std::cell::OnceCell::new();
            let fitting = |n: Vec3f| -> Vec3f {
                let e = cube.get_or_init(|| {
                    let axis = |x: f32, y: f32, z: f32| self.irradiance(at, vec3f(x, y, z), beam);
                    [axis(1.0, 0.0, 0.0), axis(-1.0, 0.0, 0.0), axis(0.0, 1.0, 0.0), axis(0.0, -1.0, 0.0), axis(0.0, 0.0, 1.0), axis(0.0, 0.0, -1.0)]
                });
                let pick = |v: f32, plus: Vec3f, minus: Vec3f| (if v >= 0.0 { plus } else { minus }) * (v * v);
                (pick(n.x, e[0], e[1]) + pick(n.y, e[2], e[3]) + pick(n.z, e[4], e[5])) * std::f32::consts::FRAC_1_PI
            };
            let seen = pad.lights.seen(d, texel, lit, halo, visibility, &fitting, &|_| 1.0);
            if seen == super::runway::LightsSeen::default() {
                continue;
            }
            // (the lights stand within half a metre of the deck: a part the look meets short of that band hides them)
            if d.y < 0.0 {
                let near = (self.min.y + 0.6) / d.y;
                if self.cast(Vec3f::default(), d).is_some_and(|hit| !hit.open && hit.plane != Some(FLOOR) && hit.t < near) {
                    continue;
                }
            }
            // (and seen through the weather over their own distance, as the deck behind them is: where the look crosses
            // their height)
            let (k, s) = match veil.filter(|_| d.y < 0.0) {
                Some(veil) => veil(d, (self.min.y + super::runway::HELIPAD_LIGHT_M) / d.y),
                None => (1.0, Vec3f::default()),
            };
            c = c * (1.0 - seen.cover) + seen.colour * k + seen.light * k + s * seen.cover;
        }
        c
    }

    /// The helipads' lights' light on the deck at `hit` seen along `d` for a lookup `texel` radians wide
    /// (`RunwayLights::pools`, over the texel's footprint on the deck), as lit as they are; nothing by day, off the
    /// floor or without helipads.
    fn helipad_pools(&self, hit: &Hit, d: Vec3f, texel: f32) -> Vec3f {
        let lit = self.helipad_night.0;
        if self.helipads.is_empty() || !(lit > 0.0) || hit.plane != Some(FLOOR) || hit.open {
            return Vec3f::default();
        }
        let hr = (d.x * d.x + d.z * d.z).sqrt().max(1.0e-6);
        let side = hit.t * texel;
        let foot = side / (-d.y).max(1.0e-3);
        let mut e = Vec3f::default();
        for pad in &self.helipads {
            e += pad.lights.pools(hit.pos, hit.normal, [d.x / hr, d.z / hr], foot, side);
        }
        e * lit
    }

    /// The helipads' lights mirrored by the deck's wet film or standing water at the floor point `x` (metres from the
    /// eye) through facets of roughness `roughness` (a Beckmann slope variance of half its square) for a lookup
    /// `texel` radians wide (`RunwayLights::mirrored`, water's Fresnel); nothing by day or without helipads.
    fn helipad_mirrored(&self, x: Vec3f, roughness: f32, texel: f32) -> Vec3f {
        let (lit, _, visibility) = self.helipad_night;
        if self.helipads.is_empty() || !(lit > 0.0) {
            return Vec3f::default();
        }
        let s2 = 0.5 * roughness * roughness;
        self.helipads.iter().map(|pad| pad.lights.mirrored(x, s2, texel, crate::weather::WATER_F0, lit, visibility, &|_| 1.0)).fold(Vec3f::default(), |a, b| a + b)
    }

    /// The room along `d` (unit) from `o` (the map's frame, metres, inside it), as `radiance` draws a point's look:
    /// what a mirror at `o` shows of it (a chrome stand's, light_model.rs `StandProbe`).
    pub fn radiance_from(&self, o: Vec3f, d: Vec3f, beam: &dyn Fn(usize, Vec3f) -> f32, sky: &dyn Fn(Vec3f) -> Vec3f, light: &dyn Fn(usize, Vec3f, f32) -> Vec3f) -> Vec3f {
        match self.cast_seen(o, d, 0.0) {
            Some(hit) => self.radiance_of(hit, d, 0.0, beam, sky, light, None),
            None => Vec3f::default(),
        }
    }

    /// Whether the look along `d` (unit, from the camera), `texel` radians wide, passes within half a texel of a
    /// solid part's silhouette.
    fn near_part_edge(&self, d: Vec3f, texel: f32) -> bool {
        self.part_boxes.iter().any(|(housing, axis, cos_reach)| {
            if d.dot(*axis) < *cos_reach {
                return false;
            }
            ray_to_box(d, housing).is_some_and(|(excess, t, _)| excess.abs() < 0.5 * texel * t.max(0.1))
        }) || self.plant_round.iter().any(|&(i, axis, cos_reach)| {
            d.dot(axis) >= cos_reach && room_plant::cylinder_edge(&self.plant.parts[i], d).is_some_and(|(gap, t)| gap < 0.5 * texel * t.max(0.1))
        })
    }

    /// Whether the look along `d` (unit, from the camera), `texel` radians wide, crosses an arched room's end within
    /// half its footprint there (stretched as the end turns away) of its outline: an open end's edge against the
    /// outside, a closed one's crease with the floor, the walls and the vault (a curve crosses texel rows and columns
    /// all along it, so unsmoothed it steps on every one).
    fn near_arch_end(&self, d: Vec3f, texel: f32) -> bool {
        let Some(arch) = &self.arch else { return false };
        [self.min.z, self.max.z].iter().any(|&z| {
            let t = z / d.z;
            if !(t > 0.0 && t.is_finite()) {
                return false;
            }
            arch.distance(self.across(d * t)).abs() < 0.5 * texel * t / d.z.abs().max(0.05)
        })
    }

    /// Whether the look along `d` (unit, from the camera), `texel` radians wide, crosses an arched room's open end within
    /// `OPEN_END_REACH` of its footprint there (stretched as `near_arch_end`'s) of its outline: every texel whose tent
    /// (`OPEN_END_LOOKS`) the outline crosses, a corner's too.
    fn near_open_arch_end(&self, d: Vec3f, texel: f32) -> bool {
        let Some(arch) = &self.arch else { return false };
        [(NORTH, self.min.z), (SOUTH, self.max.z)].iter().any(|&(k, z)| {
            let t = z / d.z;
            if !(self.open[k] && t > 0.0 && t.is_finite()) {
                return false;
            }
            arch.distance(self.across(d * t)).abs() < OPEN_END_REACH * texel * t / d.z.abs().max(0.05)
        })
    }

    /// Whether the look along `d` (unit, from the camera), `texel` radians wide, its cast landing at `hit`, lands on one
    /// of the room's planes within half its footprint there (`Room::foot`) of the plane's edge (a crease with the next
    /// plane, an open wall's edge) or of a real window's or a door's outline in it: lines that cross texel rows and
    /// columns all along them, so, unsmoothed, step on every one.
    fn near_crease(&self, hit: &Hit, d: Vec3f, texel: f32) -> bool {
        let Some(k) = hit.plane else { return false };
        let half = 0.5 * Room::foot(hit, d, hit.t, texel);
        let (u, v) = self.uv(k, hit.pos);
        let ((u0, u1), (v0, v1)) = self.plane_range(k);
        if (u - u0).min(u1 - u).min(v - v0).min(v1 - v) < half {
            return true;
        }
        self.real.iter().filter(|w| w.plane == k).any(|w| {
            let q = hit.pos - w.center;
            let (a, b) = (q.dot(w.u).abs() - w.half.x, q.dot(w.v).abs() - w.half.y);
            let gap = if a > 0.0 && b > 0.0 { (a * a + b * b).sqrt() } else { a.max(b).abs() };
            gap < half
        })
    }

    /// [`Self::radiance`] along the one direction `d`.
    fn radiance_along(&self, d: Vec3f, texel: f32, beam: &dyn Fn(usize, Vec3f) -> f32, sky: &dyn Fn(Vec3f) -> Vec3f, light: &dyn Fn(usize, Vec3f, f32) -> Vec3f, veil: Option<&Veil<'_>>) -> Vec3f {
        match self.cast_seen(Vec3f::default(), d, texel) {
            Some(hit) => self.radiance_of(hit, d, texel, beam, sky, light, veil),
            None => Vec3f::default(),
        }
    }

    /// [`Self::radiance_along`] where the look along `d` landed at `hit` (its cast).
    #[allow(clippy::too_many_arguments)]
    fn radiance_of(&self, hit: Hit, d: Vec3f, texel: f32, beam: &dyn Fn(usize, Vec3f) -> f32, sky: &dyn Fn(Vec3f) -> Vec3f, light: &dyn Fn(usize, Vec3f, f32) -> Vec3f, veil: Option<&Veil<'_>>) -> Vec3f {
        if hit.open {
            let mut c = sky(d) + self.lamps_outside(d, beam);
            if let WindowPart::Glass(glass) = hit.window {
                c = self.through_glass(&hit, d, glass, c, texel, beam, sky, light);
            }
            let c = self.over_rail(d, hit.t, texel, c, beam);
            return self.over_rigging(d, hit.t, c, beam);
        }
        let foot = Self::foot(&hit, d, hit.t, texel);
        let surface = self.surface(&hit, foot);
        // A glossy floor mirrors the room, the outside through its open walls, and the lights.
        let (gloss, roughness) = self.gloss_of(&hit);
        // (at most 1: a glossier spot, oil on concrete, never mirrors more light than reaches it)
        let (gloss, roughness) = ((gloss * surface.gloss).min(1.0), (roughness + surface.roughness).max(0.0).min(1.0));
        // What the texel holds: (its share, its gloss, its roughness, a factor on its albedo). Standing water on the
        // room's own floor adds the damp concrete (a film's sheen, darker) and the water itself (a mirror, the
        // concrete under it as dark); each mirrors on its own and the texel is their mix by area, never one surface
        // of a roughness in between (which no part of it has, and whose lobe draws a thin tube as a comb).
        let mut states = [(1.0f32, gloss, roughness, 1.0f32), (0.0, 0.0, 0.0, 1.0), (0.0, 0.0, 0.0, 1.0)];
        // the water's surface slope (x, z), for its state alone
        let mut swell = (0.0f32, 0.0f32);
        // a roof's wet film's slope (x, z) on the deck's slow waves (`FILM_SWELLS`), for the film's state alone
        let mut film_slope = (0.0f32, 0.0f32);
        if self.puddles > 0.0 && hit.plane == Some(FLOOR) && self.floor_ground().is_none() {
            let (x, z) = (hit.pos.x - self.min.x, hit.pos.z - self.min.z);
            // (a roof under the sky: wet patches drying from their ragged edges, a film with no water standing)
            let outdoors = self.open[CEILING];
            let (water, damp, soak) = if outdoors {
                let fall = self.bays.as_ref().map_or(0.0, |bays| bays.fall(hit.pos));
                let (wet, soak) = room_material::wet_patches(x, z, foot, self.puddles, PUDDLE_SEED, fall);
                // (a sunk paver's skin of rain is the patches' film, wholly soaked, where no patch lies already: inside
                // one it is as wet as its neighbours, never darker again)
                let skin = surface.skin * (1.0 - wet);
                let (wet, soak) = if skin > 0.0 { (wet + skin, (wet * soak + skin) / (wet + skin)) } else { (wet, soak) };
                // (a stone's pits hold the rain after its film has dried: water standing in them, wet or dry round them)
                let pits = surface.pits;
                (pits, wet + pits * (1.0 - wet), soak)
            } else {
                let (water, damp) = room_material::pooled(x, z, foot, self.puddles, POOL_SEED, self.slab_lie());
                (water, damp, 1.0)
            };
            // (a film thinning out toward a patch's edge: paler there, and its sheen fades into the dry floor's)
            let (soaked, sheen) = if outdoors { (WET_EDGE + (1.0 - WET_EDGE) * soak, soak) } else { (1.0, 1.0) };
            let wet = 1.0 - PUDDLE_DARKENS * soaked;
            // (and its smoothness with its sheen: at a patch's rim the film is the dry floor's roughness, so its mirror
            // fades in over the rim with its gloss; the film's whole smoothness at its rim, under the dry floor's gloss,
            // drew a low glow's image there at once, a hard edge round each patch toward the sun)
            let film_roughness = if outdoors {
                // (the film a near mirror on the deck's waves its texel resolves; the waves it no longer resolves are
                // its lobe: their share of the slopes' spread widens it toward WET_FILM_ROUGHNESS, the film seen from
                // afar, so a far wet patch never mirrors sharper than its texel's mean)
                let [a, b] = FILM_SWELLS;
                let (ka, kb) = (lod(a, foot), lod(b, foot));
                // (a roughness squared is a slope variance: it widens by the unresolved share of the waves' variance)
                let unresolved = ((1.0 - ka * ka) + 0.25 * (1.0 - kb * kb)) / 1.25;
                let r2 = FILM_ROUGHNESS * FILM_ROUGHNESS + (WET_FILM_ROUGHNESS * WET_FILM_ROUGHNESS - FILM_ROUGHNESS * FILM_ROUGHNESS) * unresolved;
                // (its slopes serve the film's state alone: none where no film lies, the dry deck's texels)
                if (ka > 0.0 || kb > 0.0) && damp > water {
                    let slope = |seed: u32| FILM_SLOPE * (gl(x, z, a, foot, seed) + 0.5 * gl(x, z, b, foot, seed ^ 0x2f6b_93c1));
                    film_slope = (slope(PUDDLE_SEED ^ 0x3c6e_f372), slope(PUDDLE_SEED ^ 0x7f4a_7c15));
                }
                roughness + (roughness.min(r2.sqrt()) - roughness) * sheen
            } else {
                roughness
            };
            // (a stain under the damp film: its fainter sheen; the dry stain's lost sheen is in `gloss` already)
            let film = if damp > water {
                let (core, spread, tracks) = self.oil(hit.pos, foot);
                DAMP_GLOSS * (1.0 - OIL_SHED * core.max(spread).max(0.6 * tracks))
            } else {
                DAMP_GLOSS
            };
            let film = film * sheen;
            // (the water in a stone's pits stands over their soaked bottom, and lies still)
            let under = if outdoors { 1.0 - 0.5 * PUDDLE_DARKENS } else { wet };
            states = [(1.0 - damp, gloss, roughness, 1.0), ((damp - water).max(0.0), gloss.max(film), film_roughness, wet), (water, 1.0, roughness.min(WATER_ROUGHNESS), under)];
            if water > 0.0 && !outdoors {
                let [a, b] = WATER_SWELLS;
                let slope = |seed: u32| WATER_SLOPE * (gl(x, z, a, foot, seed) + 0.5 * gl(x, z, b, foot, seed ^ 0x2f6b_93c1));
                swell = (slope(PUDDLE_SEED ^ 0x51ed_270b), slope(PUDDLE_SEED ^ 0x1b87_3593));
            }
        }
        // (a wall's or a vault's face in relief, a brick barrel's: lit through the normal its slope turns it to)
        let diffuse = if surface.tilt != (0.0, 0.0) && hit.plane != Some(FLOOR) {
            mul(surface.albedo, self.relief_irradiance(&hit, beam, surface.tilt)) * std::f32::consts::FRAC_1_PI
        } else {
            self.diffuse_of(&hit, surface.albedo, beam)
        };
        // (a helipad's lights' pools on the deck round their feet)
        let diffuse = diffuse + surface.albedo * self.helipad_pools(&hit, d, texel) * std::f32::consts::FRAC_1_PI;
        // (the ground under a guardrail loses the light its beam keeps off it)
        let diffuse = match self.floor_ground().and_then(|g| g.rail.as_deref()).filter(|_| hit.plane == Some(FLOOR)) {
            Some(rail) => diffuse * (1.0 - (rail.hidden)(d, texel)),
            None => diffuse,
        };
        let mut c = Vec3f::default();
        // (the states' mirror rays are one ray, but the swelled water's: it is cast once for them all; off a laid unit
        // rocked on its pedestals, about its own face's normal, never down into the floor)
        let mirror_dir = if surface.tilt != (0.0, 0.0) && hit.plane == Some(FLOOR) {
            let n = vec3f(-surface.tilt.0, 1.0, -surface.tilt.1).normalize();
            let mut r = d - n * (2.0 * d.dot(n));
            r.y = r.y.max(0.01);
            r.normalize()
        } else {
            vec3f(d.x, -d.y, d.z)
        };
        let mut level: Option<Option<Hit>> = None;
        // (and the veil over that ray, worked out once for them all as well)
        let mut level_veil: Option<(f32, Vec3f)> = None;
        for (i, (share, gloss, roughness, shade)) in states.into_iter().enumerate() {
            if !(share > 0.0) {
                continue;
            }
            let mut part = diffuse * shade;
            if gloss > 0.0 && hit.normal.y > 0.999 {
                let cos = (-d.y).max(0.0);
                let fresnel = gloss * (0.04 + 0.96 * (1.0 - cos).powi(5));
                let mut r = mirror_dir;
                let o = hit.pos + vec3f(0.0, 1.0e-4, 0.0);
                // (the water's own surface, or a roof's wet film on the deck's waves over the face it lies on)
                let own = match i {
                    2 => swell,
                    1 if film_slope != (0.0, 0.0) => (film_slope.0 - surface.tilt.0, film_slope.1 - surface.tilt.1),
                    _ => (0.0, 0.0),
                };
                let swelled = own != (0.0, 0.0);
                if swelled {
                    // the water's own normal: reflect about it, never down into the floor
                    let n = vec3f(own.0, 1.0, own.1).normalize();
                    r = d - n * (2.0 * d.dot(n));
                    r.y = r.y.max(0.01);
                    r = r.normalize();
                }
                let back = if swelled { self.cast(o, r) } else { *level.get_or_insert_with(|| self.cast(o, r)) };
                let texel = texel.max(self.texel);
                let mut seen = Vec3f::default();
                let reach = match back {
                    Some(back) => {
                        seen = self.mirrored_room(o, r, &back, roughness, texel, beam, sky);
                        if let (Some(veil), false) = (veil, back.open) {
                            let (k, s) = if swelled { veil(r, back.t) } else { *level_veil.get_or_insert_with(|| veil(r, back.t)) };
                            seen = seen * k + s;
                        }
                        back.t
                    }
                    None => f32::INFINITY,
                };
                // (the service pipes in standing water's sharp image: from the puddle up along the mirrored ray)
                if i == 2 && self.services.is_some() {
                    seen = self.over_services(o, r, reach, 0.5 * LINE_FOOT, hit.t, seen, beam);
                }
                // (the lights' 3D stands in front of the room mirrored behind them)
                if let Some(standing) = &self.standing {
                    seen = standing.over(o, r, roughness, texel, seen);
                }
                if let Some(mirror) = &self.mirror {
                    seen += mirror.look(o, r, reach, roughness, texel, light, false);
                }
                part = part * (1.0 - fresnel) + seen * fresnel;
                // (a helipad's lights in the wet film and the water, drawn out toward the eye by their facets)
                if i > 0 {
                    part += self.helipad_mirrored(hit.pos, roughness, texel) * gloss;
                }
            }
            c += part * share;
        }
        // (an arched room's skylights in its vault, behind its purlins)
        let c = if self.skylights.is_some() { self.eaved(&hit, foot, self.skylit(&hit, foot, self.purlin_cover(&hit, foot).0, c)) } else { c };
        let c = match veil {
            Some(veil) => {
                let (k, s) = veil(d, hit.t);
                c * k + s
            }
            None => c,
        };
        let c = self.over_rail(d, hit.t, texel, c, beam);
        self.over_rigging(d, hit.t, c, beam)
    }

    /// The ground's guardrail (`GroundRail`) where it stands in the room in front of what the look along `d` meets
    /// `reach` metres off, over `c`: lit by the room's lights, its bounce and the day through its openings.
    fn over_rail(&self, d: Vec3f, reach: f32, texel: f32, c: Vec3f, beam: &dyn Fn(usize, Vec3f) -> f32) -> Vec3f {
        let Some(rail) = self.floor_ground().and_then(|g| g.rail.as_deref()) else { return c };
        // (the rail's light is taken on six faces at each point the texel's rays meet: each street lamp's way out is
        // cast once for them all)
        let ways = std::cell::RefCell::new((Vec3f::all(f32::NAN), Vec::new()));
        let (cover, colour) = (rail.seen)(d, texel, reach, &|p, n| self.irradiance_at(p, n, beam, Some(&ways)));
        if !(cover > 0.0) {
            return c;
        }
        c * (1.0 - cover).max(0.0) + colour
    }

    /// A real window's pane seen along `d` at `hit`, `outside` beyond it: the
    /// glass (`glass` of it) lets the outside through less its Fresnel share
    /// and a little absorption, and mirrors the room at that share, 4 % seen
    /// straight on rising toward grazing: the room's surfaces where the
    /// mirrored ray meets them (the outside again through an opening) and the
    /// lights along it (`Mirror::look`, a polished surface's).
    #[allow(clippy::too_many_arguments)]
    fn through_glass(&self, hit: &Hit, d: Vec3f, glass: f32, outside: Vec3f, texel: f32, beam: &dyn Fn(usize, Vec3f) -> f32, sky: &dyn Fn(Vec3f) -> Vec3f, light: &dyn Fn(usize, Vec3f, f32) -> Vec3f) -> Vec3f {
        if !(glass > 0.0) {
            return outside;
        }
        let n = hit.normal;
        let cos = (-d.dot(n)).clamp(0.0, 1.0);
        let fresnel = glass * (0.04 + 0.96 * (1.0 - cos).powi(5));
        let r = d - n * (2.0 * d.dot(n));
        let o = hit.pos + n * 1.0e-3;
        let mut seen = Vec3f::default();
        let mut reach = f32::INFINITY;
        if let Some(back) = self.cast(o, r) {
            seen = if back.open { sky(r) } else { self.diffuse(&back, Self::foot(&back, r, hit.t + back.t, texel), beam) };
            reach = back.t;
        }
        if let Some(mirror) = &self.mirror {
            seen += mirror.look(o, r, reach, 0.0, texel.max(self.texel), light, true);
        }
        outside * ((1.0 - fresnel) * (1.0 - 0.04 * glass)) + seen * fresnel
    }

    /// The room's lights on the ground the camera sees along `d` past an
    /// opening: the ground's albedo there under each light that reaches it
    /// through an opening (its beam, the inverse square), so the light of a
    /// tunnel's or a bridge's lamps runs on out of its mouths and fades,
    /// where the outside itself (lightless, `sky`) has none of it (under a
    /// roof the street down there, `street`). None without the ground, above
    /// the horizon or past the light's reach.
    fn lamps_outside(&self, d: Vec3f, beam: &dyn Fn(usize, Vec3f) -> f32) -> Vec3f {
        let Some(ground) = &self.ground else { return Vec3f::default() };
        if self.lights.is_empty() || !(d.y < -1.0e-4) {
            return Vec3f::default();
        }
        let p = d * (self.street.unwrap_or(self.min.y) / d.y);
        let up = vec3f(0.0, 1.0, 0.0);
        let mut e = Vec3f::default();
        for l in &self.lights {
            let k = lit_by(l, p, up, beam);
            if !(k.x + k.y + k.z > 0.0) {
                continue;
            }
            // the way from the light to the ground point leaves the room through an opening, not a wall
            let to = p - l.pos;
            let reach = to.length();
            if self.cast(l.pos, to * (1.0 / reach.max(1.0e-6))).is_some_and(|hit| hit.open && hit.t < reach) {
                e += k;
            }
        }
        if !(e.x + e.y + e.z > 0.0) {
            return Vec3f::default();
        }
        mul((ground.at)(p).albedo, e) * std::f32::consts::FRAC_1_PI
    }

    /// What the floor at `o` mirrors of the room and the outside along `r`,
    /// which meets the room at `back`, for a floor of `roughness`: the share
    /// of its lobe that leaves through the open walls (`OnMouth::share`)
    /// shows the outside (`outside_mirrored`), the rest the room's surface
    /// where `r` meets it, or where `r` itself leaves, the surfaces round the
    /// opening (`beside_mouth`). So a rough floor's image of a tunnel's mouth
    /// is as blurred as its image of the sun, and a polished one's is sharp,
    /// its edge filtered over the map's texel `texel`.
    fn mirrored_room(&self, o: Vec3f, r: Vec3f, back: &Hit, roughness: f32, texel: f32, beam: &dyn Fn(usize, Vec3f) -> f32, sky: &dyn Fn(Vec3f) -> Vec3f) -> Vec3f {
        // the room's image is as sharp as the camera's texel over the whole way, blurred by the floor's lobe
        let foot = Self::foot(back, r, o.length() + back.t, texel) + roughness * roughness * back.t;
        if self.mouths.is_empty() {
            return self.diffuse(back, foot, beam);
        }
        let lobe = Lobe::new(r, roughness, texel, self.open[CEILING]);
        // (a mouth nothing comes in through, a solid door, adds its share times 0)
        let open = self.mouths.iter().filter(|mouth| mouth.glass != 0.0).filter_map(|mouth| lobe.on(mouth, o).map(|on| on.share() * mouth.glass)).sum::<f32>().min(1.0);
        if !(open > 0.0) {
            // (where `r` leaves with no share, the filter's own rounding: it sees the outside)
            return if back.open { self.outside_mirrored(o, r, roughness, texel, sky, 1.0) } else { self.diffuse(back, foot, beam) };
        }
        let inside = if open >= 1.0 {
            Vec3f::default()
        } else if back.open {
            self.beside_mouth(o, r, beam)
        } else {
            self.diffuse(back, foot, beam)
        };
        inside * (1.0 - open) + self.outside_mirrored(o, r, roughness, texel, sky, open)
    }

    /// The share of the line from `o` along `dir` (a disc's) that leaves the room through its openings: each
    /// opening's where the line meets it (`OnMouth::share`, its edge filtered over the map's texel `texel`), as much
    /// as its glass passes (a window's frame and bars as their share of it, `RealWindow::passes`); none where a part
    /// standing in the room (a column, a beam, a jamb, a door's leaf) stands across the line before it leaves, as the
    /// sun on that floor is in its shadow (`reaches_out`).
    fn line_out(&self, o: Vec3f, dir: Vec3f, texel: f32) -> f32 {
        let line = Lobe::new(dir, 0.0, texel, self.open[CEILING]);
        let out = self.mouths.iter().filter_map(|mouth| line.on(mouth, o).map(|on| on.share() * mouth.glass)).sum::<f32>().min(1.0);
        if !(out > 0.0) || self.parts.is_empty() {
            return out.max(0.0);
        }
        let reach = self.cast_built(o, dir, 0.0).map_or(f32::INFINITY, |hit| hit.t);
        if self.cast_parts(o, dir, reach).is_some() {
            0.0
        } else {
            out
        }
    }

    /// The room round the opening the mirrored ray `r` from `o` leaves
    /// through, for the part of the floor's lobe that does not leave: the
    /// surface at each of the opening's four edges, level with where `r`
    /// meets its plane (a wall, the ceiling, the floor or a cove meeting it
    /// there), weighted by the inverse square of the way to that edge. At an
    /// edge it is the surface there, so the room's image runs on unbroken
    /// across the opening's edge. Black where that is open too.
    fn beside_mouth(&self, o: Vec3f, r: Vec3f, beam: &dyn Fn(usize, Vec3f) -> f32) -> Vec3f {
        for mouth in &self.mouths {
            let along = r.dot(mouth.normal);
            if !(along < -1.0e-3) {
                continue;
            }
            let t = (mouth.center - o).dot(mouth.normal) / along;
            let p = o + r * t - mouth.center;
            let (u, v) = (p.dot(mouth.u), p.dot(mouth.v));
            // (an arched end's edges: its outline over `u` on top, and level with `v` its walls or its arc)
            let (side, top) = match &mouth.arch {
                Some(arch) => (arch.half_width(v + mouth.half.y), arch.roof(u) - mouth.half.y),
                None => (mouth.half.x, mouth.half.y),
            };
            if !(t > 0.0) || u.abs() > mouth.half.x || v < -mouth.half.y || v > top {
                continue;
            }
            // Each edge: the way to it, and from a centimetre inside the room and the
            // opening, level with `r`'s point, the way out across it to its surface.
            let (inner_u, inner_v) = (side - 0.01, top - 0.01);
            // (under the strip over a parapet the surface is the parapet's face just under its top, not the floor
            // at its foot: there the way runs into the wall from a centimetre under the strip)
            let wall = plane_of(mouth.normal);
            let over_parapet = wall >= WEST && !self.open[wall] && self.parapet.is_some_and(|top| (mouth.center.y - mouth.half.y - top).abs() < 1.0e-4);
            let bottom = if over_parapet { (mouth.u * u + mouth.v * -(mouth.half.y + 0.01), -mouth.normal) } else { (mouth.u * u + mouth.v * -(mouth.half.y - 0.01), -mouth.v) };
            let edges = [
                (side - u, mouth.u * inner_u + mouth.v * v, mouth.u),
                (side + u, mouth.u * -inner_u + mouth.v * v, -mouth.u),
                (top - v, mouth.u * u + mouth.v * inner_v, mouth.v),
                (mouth.half.y + v, bottom.0, bottom.1),
            ];
            let (mut sum, mut weight) = (Vec3f::default(), 0.0f32);
            for (gap, from, out) in edges {
                let w = 1.0 / (gap * gap + 1.0e-8);
                if let Some(hit) = self.cast(mouth.center + from + mouth.normal * 0.01, out) {
                    if !hit.open {
                        // (the room's mean there: a blend of four points needs no finer detail)
                        sum += self.diffuse(&hit, BESIDE_MOUTH_FOOT, beam) * w;
                    }
                }
                weight += w;
            }
            return sum / weight;
        }
        Vec3f::default()
    }

    /// The outside's table's width: under an open ceiling a quarter of the map's width the mirror is built for, from
    /// OUTSIDE_W to OUTSIDE_SKY_W (a 2048 map's), so a preview builds a smaller one; else OUTSIDE_W.
    fn outside_w(&self) -> usize {
        if !self.open[CEILING] {
            return OUTSIDE_W;
        }
        if !(self.texel > 0.0) {
            return OUTSIDE_SKY_W;
        }
        let quarter = (std::f32::consts::TAU / self.texel / 4.0).round() as usize;
        quarter.clamp(OUTSIDE_W, OUTSIDE_SKY_W) / 2 * 2
    }

    /// The outside along the mirrored ray `r` as a floor of `roughness`
    /// mirrors it. The sky is `sky(r)` as sharp as it is under a narrow lobe,
    /// and under a wide one the outside's table blurred over the lobe; a ray
    /// on a disc (the sun, the moon) reads the sky just beside it, and each disc is
    /// spread instead over the floor's lobe (about 1.4 roughness^2 radians
    /// across, drawn out toward the camera, as `mirror_lobe`), never less
    /// than its own size, its edges faded over the map's texel `texel`, its
    /// irradiance kept: a texel's sample shows its glint at the energy it
    /// has, wherever the texel falls, and a rough road blurs it.
    /// The sky counts at `open`, the share of the floor's lobe from `o` that
    /// leaves; a disc as much as its own line from `o` leaves (`line_out`),
    /// so the floor shows a disc's glint only where the disc itself shines on
    /// it through an opening, never where the lobe's other side meets one
    /// (a hangar's floor beside its door with the sun high over its vault).
    fn outside_mirrored(&self, o: Vec3f, r: Vec3f, roughness: f32, texel: f32, sky: &dyn Fn(Vec3f) -> Vec3f, open: f32) -> Vec3f {
        let spread = (1.4 * roughness * roughness).min(1.2);
        let streak = 1.0 / r.y.max(0.15).sqrt();
        // (under the open sky the lobe is r.y of its height wide, `open_lobe`, read through nested boxes as the
        // lights' columns are, `MirrorLayer::at`: the towers' streaks and the glow's between them, fading at the sides)
        let open_sky = self.open[CEILING];
        let (lobe_a, lobe_b) = if open_sky { open_lobe(spread, r) } else { (spread, (spread * streak).min(1.2)) };
        // A lobe within the outside's table's texel reads the sky itself, one two texels
        // wide or more the table blurred over it, and between the two blend.
        let wide = self.outside_w();
        let table_texel = std::f32::consts::TAU / wide as f32;
        let blurred = if self.outside.is_some() { smooth(table_texel, 2.0 * table_texel, spread) } else { 0.0 };
        let mut seen = Vec3f::default();
        if blurred < 1.0 {
            seen += sky(self.off_discs(r)) * (1.0 - blurred);
        }
        if let Some(table) = self.outside.as_ref().filter(|_| blurred > 0.0) {
            let pad = (wide / 2) as f64;
            let mean = if open_sky {
                nested_lobe_mean(table, r, lobe_a, lobe_b, wide as f64, pad, None, true)
            } else {
                lobe_mean(table, r, lobe_a, lobe_b, wide as f64, pad)
            };
            seen += mean * blurred;
        }
        let mut seen = seen * open;
        for sun in &self.daylight {
            let along = r.dot(sun.dir);
            if !(along > 0.0) {
                continue;
            }
            // The ray's angles from the disc across (horizontal) and up, in the disc's tangent plane.
            let across = perpendicular(sun.dir);
            let up = Vec3f::cross(sun.dir, across);
            let (x, y) = (r.dot(across).atan2(along), r.dot(up).atan2(along));
            // The disc's light over the lobe: a rectangle of half angles a and b on the tangent plane, its irradiance
            // spread over its solid angle. Under the open sky a smooth window instead (a biweight 1.5 times the lobe
            // each way, never under 1.5 discs, its integral 16/15 a side): a glint that fades from its middle to its
            // ends and sides, where the rectangle, or nested ones, drew a lit slab with hard stepped sides.
            // The window's solid angle is its integral over the two angles (ha hb (16/15)^2) times the solid angle a
            // unit of them holds, sec^2 x sec^2 y / (1 + tan^2 x + tan^2 y)^1.5, taken at the window's rms angles
            // (a biweight's is 1/sqrt 7 of its half width): 1 for a narrow glint, less for a rough deck's wide one; the
            // half widths held under 1.4 radians, where the tangent plane still holds them.
            let share = if open_sky {
                let (ha, hb) = ((1.5 * lobe_a.max(sun.radius)).min(1.4), (1.5 * lobe_b.max(sun.radius)).min(1.4));
                let k = |t: f32| (1.0 - t * t).max(0.0).powi(2);
                let (ta, tb) = ((ha / 7.0f32.sqrt()).tan(), (hb / 7.0f32.sqrt()).tan());
                let unit = (1.0 + ta * ta) * (1.0 + tb * tb) / (1.0 + ta * ta + tb * tb).powf(1.5);
                // (under the open sky the disc counts as the sky does, at the lobe's share that leaves, `open`)
                k(x / ha) * k(y / hb) / (ha * hb * (16.0f32 / 15.0).powi(2) * unit) * open
            } else {
                let (a, b) = (lobe_a.max(sun.radius), lobe_b.max(sun.radius));
                let cover = stripe(x, a, texel) * stripe(y, b, texel);
                // (a disc counts as much as its own line from `o` leaves the room, `line_out`)
                let out = if cover > 0.0 { self.line_out(o, sun.dir, texel) } else { 0.0 };
                if out > 0.0 {
                    let (ta, tb) = (a.tan(), b.tan());
                    cover * out / (4.0 * (ta * tb / (1.0 + ta * ta + tb * tb).sqrt()).atan())
                } else {
                    0.0
                }
            };
            if share > 0.0 {
                seen += sun.irradiance * share;
            }
        }
        seen
    }

    /// `d`, or where it falls on a disc outside (the sun, the moon), the sky
    /// just beside the disc, which the floor's mirror spreads on its own.
    fn off_discs(&self, d: Vec3f) -> Vec3f {
        let mut d = d;
        for sun in &self.daylight {
            let edge = (1.5 * sun.radius).min(std::f32::consts::FRAC_PI_2);
            let along = d.dot(sun.dir);
            if along > edge.cos() {
                let side = d - sun.dir * along;
                let side = if side.length() > 1.0e-6 { side.normalize() } else { perpendicular(sun.dir) };
                d = sun.dir * edge.cos() + side * edge.sin();
            }
        }
        d
    }

    /// The service pipes the ray from `o` along `d` passes in front of the room (`t_room` along it), into `hits` as
    /// (distance from `o`, cover, normal, albedo), their edges faded over `foot` radians of a look that has run `t0`
    /// metres before `o` (0 from the camera; the camera's way to a puddle for its mirror): each pipe's closest approach,
    /// and each row of upright rods' and of the brackets' struts' nearest to the ray (the one by the place the ray
    /// passes its line), so a lookup's cost does not grow with the rods. Each covers the share of the texel's footprint
    /// it takes (`stripe`: a 6 mm rod far off is a faint line, never a wide one); a pipe is the clamp's galvanised band
    /// where it passes one. A ray that never runs through the height they hang at passes none.
    #[allow(clippy::too_many_arguments)]
    fn services_along(&self, services: &Services, o: Vec3f, d: Vec3f, t_room: f32, foot: f32, t0: f32, hits: &mut Vec<(f32, f32, Vec3f, Vec3f)>) {
        let (lo, hi) = (services.lo - o, services.hi - o);
        // where the ray runs through the height they hang at: past their box, or behind the room, it passes none
        let (t_in, t_out) = if d.y.abs() > 1.0e-9 {
            let (a, b) = (lo.y / d.y, hi.y / d.y);
            (a.min(b).max(0.0), a.max(b))
        } else if lo.y <= 0.0 && 0.0 <= hi.y {
            (0.0, t_room)
        } else {
            return;
        };
        let (t_out, slack) = (t_out.min(t_room), 0.1 + foot * (t0 + t_out));
        let ((x0, x1), (z0, z1)) = ((d.x * t_in, d.x * t_out), (d.z * t_in, d.z * t_out));
        if !(t_in < t_out) || x0.max(x1) < lo.x - slack || x0.min(x1) > hi.x + slack || z0.max(z1) < lo.z - slack || z0.min(z1) > hi.z + slack {
            return;
        }
        let cover = |t: f32, gap: f32, radius: f32| stripe(gap, radius, 2.0 * foot * (t0 + t));
        // (the ray's closest approach to a level line along z (or x) at `across` and `y` in the room: its distance
        // from `o`, the gap, where along the line in the room, the normal)
        let to_run = |along_z: bool, across: f32, y: f32, radius: f32| {
            let (oc, oa) = if along_z { (o.x, o.z) } else { (o.z, o.x) };
            ray_to_run(d, along_z, across - oc, y - o.y, radius).map(|(t, gap, along, normal)| (t, gap, along + oa, normal))
        };
        // (whether a run's place `along` lies in a clamp of a row starting at `start`, every `step`, `count` of them)
        let clamped = |along: f32, start: f32, step: f32, count: usize| {
            let k = ((along - start) / step).round().clamp(0.0, count.saturating_sub(1) as f32);
            (along - (start + k * step)).abs() < CLAMP_HALF
        };
        let pipe = |run: &Run, clamps: Option<(f32, f32, usize)>, hits: &mut Vec<(f32, f32, Vec3f, Vec3f)>| {
            let Some((t, gap, along, normal)) = to_run(run.along_z, run.across, run.y, run.radius) else { return };
            if t >= t_room || along < run.from || along > run.to {
                return;
            }
            let (radius, albedo) = match clamps {
                Some((start, step, count)) if clamped(along, start, step, count) => (run.radius + CLAMP_THICK, Vec3f::all(GALVANISED_ALBEDO)),
                _ => (run.radius, run.albedo),
            };
            let cover = cover(t, gap, radius);
            if cover > 0.0 {
                hits.push((t, cover, normal, albedo));
            }
        };
        let rods = |row: &Ticks, hits: &mut Vec<(f32, f32, Vec3f, Vec3f)>| {
            // where the ray's track on the ground crosses the row's line, and the rod nearest it
            let (dc, da) = if row.along_z { (d.x, d.z) } else { (d.z, d.x) };
            let (oc, oa) = if row.along_z { (o.x, o.z) } else { (o.z, o.x) };
            if !(dc.abs() > 1.0e-6) {
                return;
            }
            let along = oa + (row.across - oc) / dc * da;
            let k = ((along - row.start) / row.step).round().clamp(0.0, (row.tops.len() - 1) as f32);
            let a = row.start + k * row.step;
            let (lo, hi) = (row.y0, row.tops[k as usize]);
            let (p, q) = if row.along_z { (vec3f(row.across, lo, a), vec3f(row.across, hi, a)) } else { (vec3f(a, lo, row.across), vec3f(a, hi, row.across)) };
            let Some((t, gap, normal)) = ray_to_segment(d, p - o, q - o) else { return };
            if !(t > 0.0) || t >= t_room {
                return;
            }
            let cover = cover(t, gap, row.radius);
            if cover > 0.0 {
                hits.push((t, cover, normal, row.albedo));
            }
        };
        let clamps = services.struts.first().map(|st| (st.start, st.step, st.count));
        for run in &services.mains {
            pipe(run, clamps, hits);
        }
        // the branches whose line the ray's track crosses within their height (the branch, its hangers above it, its
        // heads under it), with the slack of a footprint
        let (b_lo, b_hi) = (o.z + z0.min(z1) - slack, o.z + z0.max(z1) + slack);
        let crossed = || services.branches.iter().filter(move |b| b.0.across >= b_lo && b.0.across <= b_hi);
        for (run, hangers, _) in crossed() {
            pipe(run, Some((hangers.start, hangers.step, hangers.tops.len())), hits);
        }
        // each side's strut by the place the ray's track passes the struts' middle
        if d.x.abs() > 1.0e-6 {
            for st in &services.struts {
                let t = (0.5 * (st.from + st.to) - o.x) / d.x;
                let k = ((o.z + d.z * t - st.start) / st.step).round().clamp(0.0, st.count.saturating_sub(1) as f32);
                let run = Run { along_z: false, across: st.start + k * st.step, y: st.y, from: st.from, to: st.to, radius: st.radius, albedo: Vec3f::all(GALVANISED_ALBEDO) };
                pipe(&run, None, hits);
            }
        }
        for row in &services.rods {
            rods(row, hits);
        }
        for (_, hangers, heads) in crossed() {
            rods(hangers, hits);
            rods(heads, hits);
        }
    }

    /// The service pipes (`services_along`) a look from `o` along `d` passes before `t_room`, over `c`: lit as the room
    /// lights them at their own places (the nearest laid last). `t0` and `foot` as `services_along`'s.
    #[allow(clippy::too_many_arguments)]
    fn over_services(&self, o: Vec3f, d: Vec3f, t_room: f32, foot: f32, t0: f32, c: Vec3f, beam: &dyn Fn(usize, Vec3f) -> f32) -> Vec3f {
        let Some(services) = &self.services else { return c };
        let mut hits = RIGGING_HITS.with(|h| std::mem::take(&mut *h.borrow_mut()));
        hits.clear();
        self.services_along(services, o, d, t_room, foot, t0, &mut hits);
        let mut c = c;
        if !hits.is_empty() {
            hits.sort_by(|a, b| b.0.total_cmp(&a.0));
            let from = hits.iter().rposition(|hit| hit.1 >= 1.0).unwrap_or(0);
            let k = std::f32::consts::FRAC_1_PI;
            for &(t, cover, normal, albedo) in &hits[from..] {
                let e = self.irradiance(o + d * t, normal, beam);
                let lit = vec3f(e.x * (albedo.x * k), e.y * (albedo.y * k), e.z * (albedo.z * k));
                c = c + (lit - c) * cover;
            }
        }
        RIGGING_HITS.with(|h| *h.borrow_mut() = hits);
        c
    }

    /// An arched room's steel (`Steel`) the ray along `d` passes in front of the room (`t_room`), into `hits` as
    /// (distance, cover, normal, albedo), their edges faded over `foot` radians. Each truss stands in a plane across the
    /// room (a rib, a girder) or along it (a tie): where the ray crosses that plane, the member nearest the crossing
    /// (`Truss::nearest`), as wide as the ray sees it there, its width in the plane and the way the ray runs through its
    /// thickness across it, and covering its share of the texel's footprint on the plane (stretched as the plane turns
    /// away along the member's normal). Its face toward the ray: the side the ray enters through, or the face along the
    /// plane. A ray along a plane crosses none of its trusses. The fly braces are rods.
    fn steel_along(&self, steel: &Steel, d: Vec3f, t_room: f32, foot: f32, hits: &mut Vec<(f32, f32, Vec3f, Vec3f)>) {
        let Some(arch) = &self.arch else { return };
        // A member of a truss in a plane the ray crosses at `t`: `d2` the ray's part in the plane's frame, `dn` its
        // part through the plane (positive), `slab` the member's half thickness; the plane's normal toward the ray and
        // the frame's axes in the room.
        let seen = |t: f32, m: Member, d2: Vec2f, dn: f32, slab: f32, face: Vec3f, ax: Vec3f, ay: Vec3f| -> Option<(f32, f32, Vec3f, Vec3f)> {
            let k = d2.x * m.normal.x + d2.y * m.normal.y;
            let (cover, front) = member_cover(m.gap, m.half, slab, k, dn, d2.length(), 2.0 * foot * t);
            (cover > 0.0).then(|| {
                let normal = if front { face } else { (ax * m.normal.x + ay * m.normal.y) * -k.signum() };
                (t, cover, normal, steel.albedo)
            })
        };
        // (the farthest a member reaches past its middle line as a ray sees it, at a plane `t` along it)
        let slack = |t: f32, slab: f32, dn: f32| RIB_CHORD.max(GIRDER_CHORD) + slab / dn + 2.0 * foot * t / dn;
        let (deepest, round) = (steel.reach, arch.round_length());
        let dz = d.z.abs();
        if dz > 1.0e-4 {
            let (d2, face) = (vec2f(d.x, d.y), vec3f(0.0, 0.0, -d.z.signum()));
            for &z in &steel.ribs {
                let t = z / d.z;
                if !(t > 0.0 && t < t_room) {
                    continue;
                }
                let p = self.across(d * t);
                let inside = arch.inside(p);
                if inside.0 > deepest + slack(t, RIB_SLAB, dz) {
                    continue;
                }
                let m = steel.rib_member(p, inside, arch.round(p), round);
                hits.extend(seen(t, m, d2, dz, RIB_SLAB, face, vec3f(1.0, 0.0, 0.0), vec3f(0.0, 1.0, 0.0)));
            }
            for &(z, top, truss) in &steel.girders {
                let t = z / d.z;
                if !(t > 0.0 && t < t_room) {
                    continue;
                }
                let p = self.across(d * t);
                let depth = top - p.y;
                if depth < -slack(t, GIRDER_SLAB, dz) || depth > truss.top + truss.depth + slack(t, GIRDER_SLAB, dz) {
                    continue;
                }
                let m = truss.nearest((depth, vec2f(0.0, -1.0)), (p.x + arch.half, vec2f(1.0, 0.0)), true);
                hits.extend(seen(t, m, d2, dz, GIRDER_SLAB, face, vec3f(1.0, 0.0, 0.0), vec3f(0.0, 1.0, 0.0)));
            }
            for &(z, x, top) in &steel.jambs {
                let t = z / d.z;
                if !(t > 0.0 && t < t_room) {
                    continue;
                }
                let q = d * t;
                let y = q.y - self.min.y;
                if !(y > 0.0 && y < top) {
                    continue;
                }
                let gap = q.x - x;
                hits.extend(seen(t, Member { gap, normal: vec2f(gap.signum(), 0.0), half: JAMB_HALF }, d2, dz, JAMB_HALF, face, vec3f(1.0, 0.0, 0.0), vec3f(0.0, 1.0, 0.0)));
            }
            for &(z, x0, x1, top, k) in &steel.leaves {
                let t = z / d.z;
                if !(t > 0.0 && t < t_room) {
                    continue;
                }
                let q = d * t;
                // (its footprint on the leaf's plane, metres)
                let f = foot * t / dz.max(0.05);
                let (mx, my) = (0.5 * (x0 + x1), self.min.y + 0.5 * top);
                let cover = stripe(q.x - mx, 0.5 * (x1 - x0), 2.0 * f) * stripe(q.y - my, 0.5 * top, 2.0 * f);
                if cover > 0.0 {
                    let albedo = self.side_surface(Side::Wall, q, face, f).albedo * LEAF_TONE[k % LEAF_TONE.len()];
                    hits.push((t, cover, face, albedo));
                }
            }
        }
        let dx = d.x.abs();
        if dx > 1.0e-4 {
            // (a tie's frame: along the hall, then up)
            let (d2, face, centre) = (vec2f(d.z, d.y), vec3f(-d.x.signum(), 0.0, 0.0), 0.5 * (self.min.x + self.max.x));
            for &(x, top, truss, paint) in &steel.ties {
                let t = (centre + x) / d.x;
                if !(t > 0.0 && t < t_room) {
                    continue;
                }
                let q = d * t;
                let (along, depth) = (q.z - self.min.z, self.min.y + top - q.y);
                let reach = slack(t, TIE_SLAB, dx);
                if depth < -reach || depth > truss.depth + reach || along < -reach || along > self.max.z - self.min.z + reach {
                    continue;
                }
                let m = truss.nearest((depth, vec2f(0.0, -1.0)), (along, vec2f(1.0, 0.0)), true);
                hits.extend(seen(t, m, d2, dx, TIE_SLAB, face, vec3f(0.0, 0.0, 1.0), vec3f(0.0, 1.0, 0.0)).map(|(t, cover, normal, _)| (t, cover, normal, paint)));
            }
        }
        // (the fly braces all hang high over the camera)
        if d.y > 0.0 {
            for rod in &steel.braces {
                if d.dot(rod.axis) < rod.cos_reach {
                    continue;
                }
                let Some((t, gap, normal)) = ray_to_segment(d, rod.a, rod.b) else { continue };
                if !(t > 0.0) || t >= t_room {
                    continue;
                }
                let cover = stripe(gap, rod.radius, 2.0 * foot * t);
                if cover > 0.0 {
                    hits.push((t, cover, normal, steel.albedo));
                }
            }
        }
    }

    /// `surface` at `hit` on an arched room's side walls under its intermediate columns (`Steel::columns`): their paint
    /// over what they cover, the cladding darker in the shadow beside them.
    fn columned(&self, surface: Surface, hit: &Hit, foot: f32) -> Surface {
        let Some(steel) = &self.steel else { return surface };
        if !matches!(hit.plane, Some(WEST) | Some(EAST)) || hit.window != WindowPart::None || steel.columns.is_empty() {
            return surface;
        }
        let bay = if steel.columns.len() > 1 { steel.columns[1] - steel.columns[0] } else { self.max.z - self.min.z };
        let k = ((hit.pos.z - steel.columns[0]) / bay).round().clamp(0.0, (steel.columns.len() - 1) as f32);
        let off = hit.pos.z - (steel.columns[0] + k * bay);
        let cover = stripe(off, COLUMN_HALF, foot);
        let shadow = stripe(off.abs() - COLUMN_HALF - 0.5 * COLUMN_SHADOW.0, 0.5 * COLUMN_SHADOW.0, foot);
        if !(cover > 0.0 || shadow > 0.0) {
            return surface;
        }
        let albedo = surface.albedo * (1.0 - COLUMN_SHADOW.1 * shadow);
        Surface { albedo: albedo + (steel.albedo - albedo) * cover, ..surface }
    }

    /// The stands and the grid in front of the room along `d`, over `c`.
    fn over_rigging(&self, d: Vec3f, t_room: f32, c: Vec3f, beam: &dyn Fn(usize, Vec3f) -> f32) -> Vec3f {
        let mut c = c;
        let foot = 0.5 * LINE_FOOT;
        for rod in &self.rods {
            if d.dot(rod.axis) < rod.cos_reach {
                continue;
            }
            let Some((t, gap, normal)) = ray_to_segment(d, rod.a, rod.b) else { continue };
            if !(t > 0.0) || t >= t_room {
                continue;
            }
            let w = foot * t;
            let cover = smooth(rod.radius + w, (rod.radius - w).min(rod.radius * 0.5), gap);
            if cover > 0.0 {
                let lit = self.irradiance(d * t, normal, beam) * (rod.albedo * std::f32::consts::FRAC_1_PI);
                c = c + (lit - c) * cover;
            }
        }
        for (axis, cos_reach, rods) in &self.plant_rods {
            if d.dot(*axis) < *cos_reach {
                continue;
            }
            for rod in rods {
                if d.dot(rod.axis) < rod.cos_reach {
                    continue;
                }
                let Some((t, gap, normal)) = ray_to_segment(d, rod.a, rod.b) else { continue };
                if !(t > 0.0) || t >= t_room {
                    continue;
                }
                let w = foot * t;
                let cover = smooth(rod.radius + w, (rod.radius - w).min(rod.radius * 0.5), gap);
                if cover > 0.0 {
                    let lit = self.irradiance(d * t, normal, beam) * (rod.albedo * std::f32::consts::FRAC_1_PI);
                    c = c + (lit - c) * cover;
                }
            }
        }
        if !self.housings.is_empty() || self.services.is_some() || self.steel.is_some() {
            // The bodies and their wires the ray passes, and the service pipes: where, how much of the texel each
            // covers, its normal there and its albedo.
            let mut hits = RIGGING_HITS.with(|h| std::mem::take(&mut *h.borrow_mut()));
            hits.clear();
            if let Some(services) = &self.services {
                self.services_along(services, Vec3f::default(), d, t_room, foot, 0.0, &mut hits);
            }
            if let Some(steel) = &self.steel {
                self.steel_along(steel, d, t_room, foot, &mut hits);
            }
            for group in &self.housings {
                group.near(d, t_room, |(housing, axis, cos_reach, wires)| {
                    // A wire is far thinner than the fade: the share of the texel's footprint it takes.
                    for wire in wires.iter().flatten() {
                        if d.dot(wire.axis) < wire.cos_reach {
                            continue;
                        }
                        let Some((t, gap, normal)) = ray_to_segment(d, wire.a, wire.b) else { continue };
                        if !(t > 0.0) || t >= t_room {
                            continue;
                        }
                        let cover = stripe(gap, wire.radius, 2.0 * foot * t);
                        if cover > 0.0 {
                            hits.push((t, cover, normal, Vec3f::all(WIRE_ALBEDO)));
                        }
                    }
                    if d.dot(*axis) < *cos_reach {
                        return;
                    }
                    let Some((excess, t, normal)) = ray_to_box(d, housing) else { return };
                    if t >= t_room {
                        return;
                    }
                    let w = foot * t;
                    let cover = smooth(w, -w, excess);
                    if cover > 0.0 {
                        let albedo = match normal.dot(housing.axes[2]) > 0.5 {
                            true if housing.dome => Vec3f::all(bell_inside(housing)),
                            true => Vec3f::all(housing.face),
                            // (a bell's skirt and lip are its pale enamel, its cap the housing's colour)
                            false if housing.dome => {
                                let z = (d * t - housing.centre).dot(-housing.axes[2]) / (2.0 * housing.half.z).max(1.0e-6) + 0.5;
                                bell_paint(z).unwrap_or(housing.albedo)
                            }
                            false => housing.albedo,
                        };
                        hits.push((t, cover, normal, albedo));
                    }
                });
            }
            // Laid over the room from the farthest to the nearest, so a nearer body hides a wire or a body behind it
            // whatever order their lights come in; what lies behind the nearest one that covers the whole texel is
            // not lit at all.
            hits.sort_by(|a, b| b.0.total_cmp(&a.0));
            let from = hits.iter().rposition(|hit| hit.1 >= 1.0).unwrap_or(0);
            for &(t, cover, normal, albedo) in &hits[from..] {
                let e = self.irradiance(d * t, normal, beam);
                let k = std::f32::consts::FRAC_1_PI;
                let lit = vec3f(e.x * (albedo.x * k), e.y * (albedo.y * k), e.z * (albedo.z * k));
                c = c + (lit - c) * cover;
            }
            RIGGING_HITS.with(|h| *h.borrow_mut() = hits);
        }
        if let Some(spacing) = self.grid {
            let y = self.max.y - GRID_DROP;
            if d.y > 1.0e-4 {
                let t = y / d.y;
                if t < t_room {
                    let p = d * t;
                    let centre = (self.min + self.max) * 0.5;
                    let off = |v: f32| {
                        let s = v / spacing;
                        (s - s.round()).abs() * spacing
                    };
                    // Seen at a slant the pipe's band on the plane is wider.
                    let w = foot * t / d.y.max(0.08);
                    let cx = smooth(PIPE_RADIUS + w, (PIPE_RADIUS - w).min(0.5 * PIPE_RADIUS), off(p.x - centre.x));
                    let cz = smooth(PIPE_RADIUS + w, (PIPE_RADIUS - w).min(0.5 * PIPE_RADIUS), off(p.z - centre.z));
                    let cover = cx.max(cz);
                    if cover > 0.0 {
                        let lit = self.irradiance(p, vec3f(0.0, -1.0, 0.0), beam) * (PIPE_ALBEDO * std::f32::consts::FRAC_1_PI);
                        c = c + (lit - c) * cover;
                    }
                }
            }
        }
        c
    }
}

/// The light `l` gives a surface at `x` facing `n`, through its beam when shaped.
fn lit_by(l: &RoomLight, x: Vec3f, n: Vec3f, beam: &dyn Fn(usize, Vec3f) -> f32) -> Vec3f {
    let Some((k, w)) = facing(l, x, n) else { return Vec3f::default() };
    let k = if l.shaped_beam { k * beam(l.entry, w) } else { k };
    l.intensity * k
}

/// The light `l`, a bare Lambertian face, gives a surface at `x` facing `n`.
fn light_on(l: &RoomLight, x: Vec3f, n: Vec3f) -> Vec3f {
    facing(l, x, n).map_or(Vec3f::default(), |(k, _)| l.intensity * k)
}

/// The form factor of `l` at `x` facing `n` (its cosines over the distance
/// squared and its near-field term) and the way toward it; None where either
/// faces away.
fn facing(l: &RoomLight, x: Vec3f, n: Vec3f) -> Option<(f32, Vec3f)> {
    let v = l.pos - x;
    // The cosines' signs first, before the distance: most pairs face away.
    let (at_surface, at_light) = (n.dot(v), if l.omni { v.length() } else { -l.normal.dot(v) });
    if !(at_surface > 0.0) || !(at_light > 0.0) {
        return None;
    }
    let r2 = v.dot(v).max(1.0e-6);
    let inv = 1.0 / r2.sqrt();
    Some((at_surface * at_light * (inv * inv) / (r2 + l.near), v * inv))
}

/// The plane a box hit's inward normal names.
fn plane_of(n: Vec3f) -> usize {
    if n.y > 0.5 {
        FLOOR
    } else if n.y < -0.5 {
        CEILING
    } else if n.x > 0.5 {
        WEST
    } else if n.x < -0.5 {
        EAST
    } else if n.z > 0.5 {
        NORTH
    } else {
        SOUTH
    }
}

/// Plane `k`'s inward normal.
fn plane_normal(k: usize) -> Vec3f {
    match k {
        FLOOR => vec3f(0.0, 1.0, 0.0),
        CEILING => vec3f(0.0, -1.0, 0.0),
        WEST => vec3f(1.0, 0.0, 0.0),
        EAST => vec3f(-1.0, 0.0, 0.0),
        NORTH => vec3f(0.0, 0.0, 1.0),
        _ => vec3f(0.0, 0.0, -1.0),
    }
}

/// A real window (`RoomWindow`, as clamp() holds it) in the room between `min`
/// and `max`: its rectangle on its wall, held inside the wall (a hand's width
/// off its edges, and under a parapet's top `parapet`, over which the wall
/// stands open), its frame and bars, and its panes; None on an open wall or
/// where nothing of it is left inside the wall. In an arched room (`arch`)
/// its top stays a hand's width under the springing on a side wall and under
/// the outline at both its upper corners on an end.
#[allow(clippy::too_many_arguments)]
fn real_window(p: &RoomWindow, min: Vec3f, max: Vec3f, parapet: Option<f32>, open: &[bool; 6], arch: Option<&ArchSection>, wall: Vec3f, floor: Vec3f) -> Option<RealWindow> {
    let p = p.clamped();
    let plane = [NORTH, SOUTH, EAST, WEST][p.wall_index()];
    if open[plane] {
        return None;
    }
    let mid = (min + max) * 0.5;
    let up = vec3f(0.0, 1.0, 0.0);
    // its wall's own axis along it (`Room::openings`'), where the wall stands, and how far "along" points along it:
    // toward the east on the north and south walls, toward the north (-z) on the east and west walls
    let (u, wall_at, along_sign, span) = match plane {
        NORTH => (vec3f(1.0, 0.0, 0.0), vec3f(mid.x, 0.0, min.z), 1.0, (min.x, max.x)),
        SOUTH => (vec3f(1.0, 0.0, 0.0), vec3f(mid.x, 0.0, max.z), 1.0, (min.x, max.x)),
        EAST => (vec3f(0.0, 0.0, 1.0), vec3f(max.x, 0.0, mid.z), -1.0, (min.z, max.z)),
        _ => (vec3f(0.0, 0.0, 1.0), vec3f(min.x, 0.0, mid.z), -1.0, (min.z, max.z)),
    };
    const EDGE: f32 = 0.05;
    let along = |a: Vec3f| a.dot(u);
    let c = along(wall_at) + along_sign * p.along_m;
    let (lo_u, hi_u) = ((c - 0.5 * p.width_m).max(span.0 + EDGE), (c + 0.5 * p.width_m).min(span.1 - EDGE));
    let top = match arch {
        Some(arch) if plane == NORTH || plane == SOUTH => min.y + arch.roof(lo_u - mid.x).min(arch.roof(hi_u - mid.x)),
        Some(arch) => min.y + arch.wall,
        None => parapet.unwrap_or(max.y),
    };
    // (a door runs down to the floor)
    let (lo_v, hi_v) = if p.is_door() { (min.y, (min.y + p.height_m).min(top - EDGE)) } else { ((min.y + p.sill_m).max(min.y + EDGE), (min.y + p.sill_m + p.height_m).min(top - EDGE)) };
    if !(hi_u - lo_u > 0.05 && hi_v - lo_v > 0.05) {
        return None;
    }
    let half = vec2f(0.5 * (hi_u - lo_u), 0.5 * (hi_v - lo_v));
    let center = wall_at - u * along(wall_at) + u * (0.5 * (lo_u + hi_u)) + up * (0.5 * (lo_v + hi_v));
    let pane = vec2f(2.0 * half.x / p.panes_x as f32, 2.0 * half.y / p.panes_y as f32);
    let bar = (0.5 * p.frame_m).min(0.45 * pane.x.min(pane.y));
    let depth = p.depth_m.unwrap_or(ROOM_WINDOW_DEPTH_M).clamp(0.0, 1.0);
    // the frame stands two thirds of the way out in the wall, as deep as its bars are wide (at most the wall)
    let bar_depth = (2.0 * bar).min(depth);
    let set = (0.65 * depth).max(0.5 * bar_depth).min((depth - 0.5 * bar_depth).max(0.5 * bar_depth));
    let out = plane_normal(plane) * -1.0;
    let glass_amount = p.glass.unwrap_or(1.0).clamp(0.0, 1.0);
    let styled = (!p.is_plain()).then(|| Box::new(Styled::new(&p, half, depth, glass_amount, wall, floor, lo_v - min.y, top - hi_v)));
    Some(RealWindow { plane, center, u, v: up, half, bar, pane, out, depth, set, bar_depth, glass_amount, styled })
}

/// A point of plane `k` in the plane's own coordinates: (x, z) on the floor
/// and the ceiling, (z, y) on the east and west walls, (x, y) on the others.
fn plane_uv(k: usize, p: Vec3f) -> (f32, f32) {
    match k {
        FLOOR | CEILING => (p.x, p.z),
        WEST | EAST => (p.z, p.y),
        _ => (p.x, p.y),
    }
}

/// A horizontal unit vector square to `d` (unit); +x for a vertical `d`.
fn perpendicular(d: Vec3f) -> Vec3f {
    let h = vec3f(d.z, 0.0, -d.x);
    let len = h.length();
    if len > 1.0e-6 { h / len } else { vec3f(1.0, 0.0, 0.0) }
}

impl Opening {

    /// The outside's light through the opening, as the radiance of a
    /// Lambertian face filling it: the mean of `sky` over the half of the
    /// sphere the opening looks out at, cosine weighted (DAYLIGHT_SIDE²
    /// directions), leaving out `hot`'s discs (direction, angular radius),
    /// which shine in on their own (`disc_daylight`).
    pub fn daylight(&self, sky: &dyn Fn(Vec3f) -> Vec3f, hot: &[(Vec3f, f32)]) -> Vec3f {
        self.daylight_and_halves(sky, hot, None).0
    }

    /// [`Self::daylight`], and with it the same over the directions over the horizon and under it apart, each weighted
    /// as a level face turned up (or down) takes it, by its cosine with the vertical rather than with the opening's
    /// axis: what such a face at the mouth's lip sees through it (each the whole mean where it has none). One look at
    /// the outside per direction for all three. For a room standing on the ground at height `ground_y` (the camera's
    /// frame), a direction under the horizon looks at the ground the mouth's middle sees along it, from the camera:
    /// looked up along the direction itself, a steep one would see the ground under the room, in its shadow, where
    /// the mouth shows the ground before it.
    pub fn daylight_and_halves(&self, sky: &dyn Fn(Vec3f) -> Vec3f, hot: &[(Vec3f, f32)], ground_y: Option<f32>) -> (Vec3f, (Vec3f, Vec3f)) {
        let out = -self.normal;
        let (a, b) = (self.u, self.v);
        let n = DAYLIGHT_SIDE;
        let (mut sum, mut count) = (Vec3f::default(), 0usize);
        let mut sums = [(Vec3f::default(), 0.0f32); 2];
        for j in 0..n {
            for i in 0..n {
                // A cosine-weighted direction: an even point of the unit disc (concentric map) lifted onto the hemisphere.
                let (sx, sy) = (2.0 * (i as f32 + 0.5) / n as f32 - 1.0, 2.0 * (j as f32 + 0.5) / n as f32 - 1.0);
                let (r, phi) = if sx.abs() > sy.abs() {
                    (sx, std::f32::consts::FRAC_PI_4 * (sy / sx))
                } else {
                    (sy, std::f32::consts::FRAC_PI_2 - std::f32::consts::FRAC_PI_4 * (sx / sy))
                };
                let (px, py) = (r * phi.cos(), r * phi.sin());
                let up = (1.0 - px * px - py * py).max(0.0).sqrt();
                let d = (a * px + b * py + out * up).normalize();
                if hot.iter().any(|(dir, radius)| d.dot(*dir) > (1.5 * radius).min(std::f32::consts::FRAC_PI_2).cos()) {
                    continue;
                }
                let look = match ground_y {
                    Some(y) if d.y < -1.0e-4 && self.center.y > y => (self.center + d * ((y - self.center.y) / d.y)).normalize(),
                    _ => d,
                };
                let seen = sky(look);
                sum += seen;
                count += 1;
                // (the directions come cosine-spread about the axis: re-weighted to the vertical's cosine)
                if !(up > 1.0e-3) {
                    continue;
                }
                let w = d.y.abs() / up;
                let half = &mut sums[(d.y < 0.0) as usize];
                half.0 += seen * w;
                half.1 += w;
            }
        }
        let mean = if count == 0 { Vec3f::default() } else { sum / count as f32 };
        let whole = (sums[0].0 + sums[1].0) / (sums[0].1 + sums[1].1).max(1.0e-6);
        let half = |(sum, weight): (Vec3f, f32)| if weight > 0.0 { sum / weight } else { whole };
        (mean, (half(sums[0]), half(sums[1])))
    }

    /// The irradiance a surface at `x` facing `n` gets from the opening per
    /// unit of its radiance: the rectangle's exact form factor times pi
    /// (Lambert's formula, half the sum over its edges of the angle each
    /// spans times the cosine of its plane's normal with `n`), the rectangle
    /// first cut to the half-space `n` faces. A point at a mouth's lip sees
    /// it fill the half of its sky outward (pi / 2 on the floor beside it),
    /// a point deep inside a small far one. Four or five arctangents and
    /// square roots an opening per lookup; an arched end's one per corner of
    /// its outline (a hangar's low arch nine, a half circle's 27).
    pub fn on(&self, x: Vec3f, n: Vec3f) -> f32 {
        if let Some(arch) = &self.arch {
            // (an arched end: its outline's polygon, ArchSection::outline, in the opening's axes from its floor)
            let floor = self.center - self.v * self.half.y - x;
            let outline = arch.outline();
            let mut corners = [Vec3f::default(); ARCH_CORNERS];
            for (c, q) in corners.iter_mut().zip(outline) {
                *c = floor + self.u * q.x + self.v * q.y;
            }
            let mut poly = [Vec3f::default(); ARCH_CORNERS + 1];
            return polygon_on(&corners[..outline.len()], n, &mut poly);
        }
        let (du, dv) = (self.u * self.half.x, self.v * self.half.y);
        let c = self.center - x;
        let corners = [c - du - dv, c + du - dv, c + du + dv, c - du + dv];
        // Cut the rectangle to n . p >= 0: a quad cut by a plane keeps at most five corners.
        let mut poly = [Vec3f::default(); 5];
        polygon_on(&corners, n, &mut poly)
    }

    /// Its area, metres squared: an arched end's section's.
    pub fn area(&self) -> f32 {
        match &self.arch {
            Some(arch) => arch.area(),
            None => 4.0 * self.half.x * self.half.y,
        }
    }
}

/// Lambert's formula over the polygon `corners` (from the lit point, in order round it) for a surface facing `n`:
/// the polygon cut to n . p >= 0 (into `poly`, one corner longer than it), then half the sum over its edges of the
/// angle each spans times the cosine of its plane's normal with `n` (`Opening::on`).
fn polygon_on(corners: &[Vec3f], n: Vec3f, poly: &mut [Vec3f]) -> f32 {
    let mut count = 0;
    for i in 0..corners.len() {
        let (a, b) = (corners[i], corners[(i + 1) % corners.len()]);
        let (da, db) = (n.dot(a), n.dot(b));
        if da >= 0.0 {
            poly[count] = a;
            count += 1;
        }
        if (da >= 0.0) != (db >= 0.0) {
            poly[count] = a + (b - a) * (da / (da - db));
            count += 1;
        }
    }
    if count < 3 {
        return 0.0;
    }
    // (each corner's way to it, made unit once for both its edges)
    let mut lens = [0.0f32; ARCH_CORNERS + 1];
    for (p, len) in poly[..count].iter_mut().zip(lens.iter_mut()) {
        *len = p.length();
        if *len > 1.0e-6 {
            *p = *p / *len;
        }
    }
    let mut sum = 0.0f32;
    for i in 0..count {
        let (a, b) = (poly[i], poly[(i + 1) % count]);
        let (la, lb) = (lens[i], lens[(i + 1) % count]);
        if !(la > 1.0e-6 && lb > 1.0e-6) {
            continue;
        }
        let cross = Vec3f::cross(a, b);
        let len = cross.length();
        if len > 1.0e-9 {
            sum += len.atan2(a.dot(b)) * n.dot(cross) / len;
        }
    }
    0.5 * sum.abs()
}

/// A disc of `sky` round `dir`, `radius` across (the sun, the moon), as
/// daylight: its irradiance on a surface facing it, summed over DISC_SIDE²
/// points of the square round it.
pub fn disc_daylight(sky: &dyn Fn(Vec3f) -> Vec3f, dir: Vec3f, radius: f32) -> Daylight {
    let dir = dir.normalize();
    let helper = if dir.y.abs() < 0.9 { vec3f(0.0, 1.0, 0.0) } else { vec3f(1.0, 0.0, 0.0) };
    let right = Vec3f::cross(helper, dir).normalize();
    let up = Vec3f::cross(dir, right);
    let n = DISC_SIDE;
    let half = radius.tan();
    let cell = 2.0 * half / n as f32;
    let mut sum = Vec3f::default();
    for j in 0..n {
        for i in 0..n {
            let (x, y) = (-half + (i as f32 + 0.5) * cell, -half + (j as f32 + 0.5) * cell);
            let r2 = 1.0 + x * x + y * y;
            // The solid angle of a tangent-plane cell.
            sum += sky((dir + right * x + up * y).normalize()) * (cell * cell / (r2 * r2.sqrt()));
        }
    }
    Daylight { dir, radius, irradiance: sum }
}

/// The mirror's layers for lights at `proxies`: each light's layer index
/// and the layers' places. Up to `MIRROR_LAYERS_MAX` lights each keep their
/// own; past it the two layers whose places lie nearest are merged, again
/// and again, into one at their mean (a plane's along their normal; planes
/// facing other ways, or a plane and a sphere, as a sphere as far off), so
/// the lights mirror where they stand as nearly as the layers allow. Cost:
/// nothing up to the bound; past it a pass over the pairs per merge, a few
/// million steps at most for the longest list a map holds.
fn mirror_groups(proxies: Vec<MirrorProxy>) -> (Vec<usize>, Vec<MirrorProxy>) {
    let n = proxies.len();
    if n <= MIRROR_LAYERS_MAX {
        return ((0..n).collect(), proxies);
    }
    // How far off a place is (a plane's offset along its normal, a sphere's radius).
    let far = |p: &MirrorProxy| match *p {
        MirrorProxy::Plane { offset, .. } => offset.abs(),
        MirrorProxy::Sphere { radius } => radius,
    };
    // Two places' gap as a share of how far off they stand; places of other kinds or facing other ways last.
    let gap = |a: &MirrorProxy, b: &MirrorProxy| match (*a, *b) {
        (MirrorProxy::Plane { normal: na, offset: oa }, MirrorProxy::Plane { normal: nb, offset: ob }) if na.dot(nb) > 0.999 => {
            (oa - ob).abs() / oa.abs().max(ob.abs()).max(0.1)
        }
        (MirrorProxy::Sphere { radius: ra }, MirrorProxy::Sphere { radius: rb }) => (ra - rb).abs() / ra.max(rb).max(0.1),
        _ => 2.0 + (far(a) - far(b)).abs() / far(a).max(far(b)).max(0.1),
    };
    // Per group: its place, its lights' count and its members.
    let mut groups: Vec<(MirrorProxy, f32, Vec<usize>)> = proxies.into_iter().enumerate().map(|(i, p)| (p, 1.0, vec![i])).collect();
    while groups.len() > MIRROR_LAYERS_MAX {
        let mut best = (f32::INFINITY, 0, 1);
        for i in 0..groups.len() {
            for j in i + 1..groups.len() {
                let d = gap(&groups[i].0, &groups[j].0);
                if d < best.0 {
                    best = (d, i, j);
                }
            }
        }
        let (_, i, j) = best;
        let (pb, wb, mb) = groups.swap_remove(j);
        let (pa, wa, ma) = &mut groups[i];
        let (ka, kb) = (*wa / (*wa + wb), wb / (*wa + wb));
        *pa = match (*pa, pb) {
            (MirrorProxy::Plane { normal: na, offset: oa }, MirrorProxy::Plane { normal: nb, offset: ob }) if na.dot(nb) > 0.999 => {
                MirrorProxy::Plane { normal: (na * ka + nb * kb).normalize(), offset: oa * ka + ob * kb }
            }
            (a, b) => MirrorProxy::Sphere { radius: far(&a) * ka + far(&b) * kb },
        };
        *wa += wb;
        ma.extend(mb);
    }
    let mut group = vec![0usize; n];
    for (k, (_, _, members)) in groups.iter().enumerate() {
        for &i in members {
            group[i] = k;
        }
    }
    (group, groups.into_iter().map(|(p, _, _)| p).collect())
}

impl Mirror {
    /// The lights seen from `o` along the mirrored ray `r`, each where the
    /// ray meets its own place (`MirrorProxy::meet`, a sphere's no further
    /// than `reach`, where the room stops it), for a floor of `roughness`. A
    /// lobe no wider than its layer's texel draws the light along the
    /// camera's direction to that point (`light`), for the footprint of the
    /// map's texel `texel` there (its path from the mirrored eye, seen from the
    /// camera) or of the lobe, whichever is wider; a lobe two of the layer's
    /// texels wide or more reads the layer, blurred over it; between, the
    /// two blend. A layer's share is set where the ray meets the layer's place
    /// (a light's own when it has the layer alone), and the layer is read
    /// once, with its first light. A light the ray runs away from (a floor
    /// point beyond that light) adds nothing.
    /// With `front_only` (a window's glass, which can look at a light from behind), a light's face seen from the
    /// side away from the camera adds nothing: its back is the housing's.
    #[allow(clippy::too_many_arguments)]
    fn look(&self, o: Vec3f, r: Vec3f, reach: f32, roughness: f32, texel: f32, light: &dyn Fn(usize, Vec3f, f32) -> Vec3f, front_only: bool) -> Vec3f {
        let mut sum = Vec3f::default();
        let from_eye = o.length();
        for l in &self.lights {
            // The layer's share of the lobe, and with its first light the layer itself.
            let (mut blurred, mut read) = (0.0, Vec3f::default());
            if let Some(layer) = l.layer.map(|g| &self.layers[g]) {
                if let Some(t) = layer.proxy.meet(o, r, reach) {
                    let q = o + r * t;
                    let len = q.length().max(1.0e-4);
                    let spread = mirror_lobe(roughness, t, len);
                    blurred = smooth(layer.texel, 2.0 * layer.texel, spread);
                    if l.first && blurred > 0.0 {
                        read = layer.at(q / len, spread, r, self.nested) * blurred;
                        // (a rough deck's light off the mirrored ray comes off facets tilted toward it: their own
                        // Fresnel, at the angle between the view and the facet, where the caller's is the deck's)
                        if self.nested && !layer.centres.is_empty() {
                            let (f, held) = layer.centres.iter().fold((0.0, 0.0), |(f, held), &(centre, w)| (f + w * facet_fresnel(o, centre), held + w));
                            read = read * (f / held);
                        }
                    }
                }
            }
            if let Some(t) = l.proxy.meet(o, r, reach) {
                let behind = match l.proxy {
                    MirrorProxy::Plane { normal, offset } => front_only && !((o.dot(normal) - offset) * -offset > 0.0),
                    MirrorProxy::Sphere { .. } => false,
                };
                if blurred < 1.0 && !behind {
                    let q = o + r * t;
                    let len = q.length().max(1.0e-4);
                    let foot = (texel * (from_eye + t) / len).max(2.0 * mirror_lobe(roughness, t, len));
                    sum += light(l.entry, q / len, foot) * (1.0 - blurred);
                }
            }
            sum += read;
        }
        sum
    }
}

/// The Fresnel of the facets of a floor at `o` (from the camera) that mirror a light at `centre` to the camera, as a
/// share of the floor plane's own (Schlick, F0 0.04): at the mirror point 1; where the light lies above the mirrored
/// ray (toward the far deck) the facets lean toward the camera and meet its look less grazing, so less; nearer the
/// camera more. The floor's mirror takes its plane's Fresnel for all it mirrors; under the open sky a rough deck's
/// glossy lobe reaches a floodlight several degrees off the mirrored ray, and at a graze the plane's Fresnel there
/// is several times its facets'.
fn facet_fresnel(o: Vec3f, centre: Vec3f) -> f32 {
    let schlick = |c: f32| 0.04 + 0.96 * (1.0 - c.clamp(0.0, 1.0)).powi(5);
    let v = -o.normalize();
    let to = centre - o;
    if !(to.length() > 1.0e-4) {
        return 1.0;
    }
    let h = (v + to.normalize()).normalize();
    schlick(v.dot(h)) / schlick(v.y)
}

impl MirrorLayer {
    /// The layer along `dir` (where the mirrored ray `r` lands), blurred over
    /// a lobe of half-angle `spread` as the camera sees it, drawn out toward
    /// the camera the flatter the floor is seen, as a floor's reflections
    /// streak.
    /// With `nested` (a roof's deck under the open sky), the weighted boxes LOBE_NESTS of the lobe: a wet deck's lobe
    /// with its long tail, its mean the same; and the lobe narrowed across as a wet deck's is at a graze
    /// (`OPEN_ACROSS_UP`).
    fn at(&self, dir: Vec3f, spread: f32, r: Vec3f, nested: bool) -> Vec3f {
        let w = self.table.width() as f64;
        if !nested {
            let streak = 1.0 / r.y.max(0.15).sqrt();
            return lobe_mean(&self.table, dir, spread, spread * streak, w, 0.0);
        }
        // A facet tilted in the plane of the look turns the mirrored ray up or down by twice its tilt; one tilted
        // across it turns the ray sideways by twice its tilt times the ray's height (its sine): seen at a graze a
        // light's image on a wet deck is a column as long as the lobe and r.y of it wide. (The indoor law, the lobe as
        // wide and 1 / sqrt(r.y) of it long, at most 2.6, drew a far floodlight's image as a wide short blob with
        // straight sides, where the owner's rooftop_night's run from the horizon to the camera a degree or two wide.)
        let across = r.y.max(OPEN_ACROSS_UP);
        nested_lobe_mean(&self.table, dir, spread * across, spread, w, 0.0, self.point.as_ref(), false)
    }
}

/// The boxes a nested lobe is read through (`nested_lobe_mean`): each box's half size as a share of the lobe's, each
/// 1.38 times the next, and its share of the light. Their sum is a wet deck's glossy lobe: through its middle it falls
/// as (1 + (m / 0.34)^2)^-1.2 of its peak at m lobes out (a half at 0.3, a tenth at 0.75, a thirtieth at 1.4, a
/// thousandth at 6), the long tail of a wet film over rough concrete: the owner's rooftop_night, measured across a
/// floodlight's column 8 degrees under the horizon, falls to a half 1.35 degrees out, a tenth at 3.7 and a thirtieth
/// at 6.5, and its deck glows round the column for metres. Each box's share is the light its step of that profile
/// holds; the widest holds the rest of the tail, its edge at 6e-4 of the peak. (Eight boxes of one share each, to 2.4
/// of the lobe, fell as m^-2 and stopped: their last step still held 1/190 of the peak, so a floodlight a hundred
/// times brighter than the deck stood as a bar with hard sides and nothing round it.)
const LOBE_NESTS: [(f32, f32); 12] = [
    (0.25, 0.0691),
    (0.345, 0.0448),
    (0.476, 0.0711),
    (0.657, 0.0926),
    (0.907, 0.1035),
    (1.251, 0.1045),
    (1.727, 0.0992),
    (2.383, 0.0909),
    (3.288, 0.0817),
    (4.538, 0.0727),
    (6.262, 0.0643),
    (8.642, 0.1056),
];

/// The mean of an equirect `table` over a nested lobe (`LOBE_NESTS`) round `dir` of half-angles `across` and `up`
/// (`lobe_mean`'s), each box weighted by its share: the lobe's place on the table is found once.
/// With `point` (a layer's light as one small source) a box several times the light's own spread is drawn from the
/// point instead of the table: a soft ellipse of the box's size, its rim easing over the step to the next box's (and
/// over the light's spread), holding the same light. Read from the table, a box much wider than a small light stands
/// as a lit plateau with straight sides, and the tail's plateaus drew a fan of straight lines round a floodlight's
/// column on a wet deck; the ellipses' rims ease into one another. Each box, and each ellipse, is never under half a
/// texel across (`SummedArea::box_mean`), so a layer's resolution never widens the tail.
/// With `horizon` (the sky's table under a roof's open ceiling) no box reaches below the horizon: a floor mirrors
/// nothing under its own plane, and a rough deck's widest boxes would read the city or the sea of fog under it, and the
/// table's nadir row held past its edge.
#[allow(clippy::too_many_arguments)]
fn nested_lobe_mean(table: &impl BoxTable, dir: Vec3f, across: f32, up: f32, w: f64, pad: f64, point: Option<&LayerPoint>, horizon: bool) -> Vec3f {
    let uv = dir_to_equirect_uv([dir.x, dir.y, dir.z]);
    let h = table.height() as f64;
    let rx = (across as f64 / std::f64::consts::PI) * h / (dir.y.abs().min(0.999) as f64).acos().sin().max(0.05);
    let ry = (up as f64 / std::f64::consts::PI) * h;
    let (x, y) = (uv[0] as f64 * w + pad, uv[1] as f64 * h);
    // The light's offset from the lobe's middle (texels).
    let near = point.map(|p| ((x - pad - p.x + 0.5 * w).rem_euclid(w) - 0.5 * w, y - p.y, p));
    let half_step = LOBE_STEP.sqrt();
    let mut sum = [0.0f64; 3];
    for &(k, share) in &LOBE_NESTS {
        let k = k as f64;
        let (ax, ay) = ((k * rx).min(0.5 * w).max(0.5), (k * ry).max(0.5));
        // The point's share of this box: none while the box is under twice the light's spread, all past four times.
        let drawn = near.map_or(0.0, |(_, _, p)| smooth(2.0, 4.0, (ax.min(ay) / p.radius.max(1.0e-9)) as f32) as f64);
        if drawn < 1.0 {
            // (clipped at the horizon: the box from its top down to the horizon row, or the ray's own row below it; the
            // part of the box under the horizon mirrors nothing, its facets hidden by their neighbours at the graze, so
            // the box holds its share times the part of it left: the box's mean over that part alone packed the low
            // glow band into a far wet deck's mirror at up to twice its weight)
            let (top, bottom) = (y - ay, if horizon { (y + ay).min(0.5 * h).max(y) } else { y + ay });
            let m = table.box_mean(x, 0.5 * (top + bottom), ax, 0.5 * (bottom - top));
            let kept = if horizon { ((bottom - top) / (2.0 * ay)).clamp(0.0, 1.0) } else { 1.0 };
            for c in 0..3 {
                sum[c] += m[c] * share as f64 * (1.0 - drawn) * kept;
            }
        }
        if let Some((dx, dy, p)) = near.filter(|_| drawn > 0.0) {
            // An ellipse of the box's half-sizes, its rim easing from 1 / sqrt(step) to sqrt(step) of them widened by
            // the light's spread in them; its area (`ellipse_area`) holds the light the box would.
            let spread = p.radius / ax.min(ay);
            let (lo, hi) = ((1.0 / half_step - spread).max(0.0), half_step + spread);
            let d = (dx / ax).hypot(dy / ay);
            let inside = 1.0 - smooth(lo as f32, hi as f32, d as f32) as f64;
            if inside > 0.0 {
                let per = share as f64 * drawn * inside / (std::f64::consts::PI * ax * ay * ellipse_area(lo, hi));
                for c in 0..3 {
                    sum[c] += p.sum[c] * per;
                }
            }
        }
    }
    vec3f(sum[0] as f32, sum[1] as f32, sum[2] as f32)
}

/// An equirect's summed-area table as the lobes read it (`lobe_mean`, `nested_lobe_mean`): its height in texels, the
/// mean over a box in its texels, and that mean read round the turn's seam (`SummedArea::box_mean_wrapped`).
trait BoxTable {
    fn height(&self) -> usize;
    fn box_mean(&self, x: f64, y: f64, rx: f64, ry: f64) -> [f64; 3];
    fn box_mean_wrapped(&self, x: f64, y: f64, rx: f64, ry: f64) -> [f64; 3];
}

impl BoxTable for SummedArea<3> {
    fn height(&self) -> usize {
        SummedArea::height(self)
    }
    fn box_mean(&self, x: f64, y: f64, rx: f64, ry: f64) -> [f64; 3] {
        SummedArea::box_mean(self, x, y, rx, ry)
    }
    fn box_mean_wrapped(&self, x: f64, y: f64, rx: f64, ry: f64) -> [f64; 3] {
        SummedArea::box_mean_wrapped(self, x, y, rx, ry)
    }
}

/// Which texels of a mirror layer are drawn (`Room::with_mirror`): columns x0..x0 + w and rows y0..y0 + h, the rest
/// black. All of it, or under the open sky its lights' reach (`layer_crop`).
#[derive(Clone, Copy, Debug, PartialEq)]
struct LayerCrop {
    x0: usize,
    y0: usize,
    w: usize,
    h: usize,
}

impl LayerCrop {
    fn whole(w: usize, h: usize) -> LayerCrop {
        LayerCrop { x0: 0, y0: 0, w, h }
    }
}

/// Texels of black a crop keeps round its lights' reach (`layer_crop`): a box reaching past it reads black, as the
/// whole layer's does there (a table holds its edge texels past its border).
const CROP_MARGIN: usize = 2;

/// The texels of a mirror layer `w` x `h` whose middles may lie in one of `cones` (axis, cosine of the half angle),
/// with CROP_MARGIN of black round them: the rows over the cones' polar angles, the columns over their azimuths
/// (asin(sin a / sin p) either side of a cone of half angle a whose axis stands p from the pole). A cone round a pole,
/// or across the turn's seam, takes whole rows; one a quarter turn wide or more, the whole layer. Exact: a light draws
/// nothing outside its cone, so every lookup reads what the whole layer holds.
fn layer_crop(cones: &[(Vec3f, f32)], w: usize, h: usize) -> LayerCrop {
    let (mut x_lo, mut x_hi, mut y_lo, mut y_hi) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
    let mut all_round = false;
    for &(axis, cos) in cones {
        let half = (cos.clamp(-1.0, 1.0) as f64).acos();
        if !(half < std::f64::consts::FRAC_PI_2) || !(axis.length() > 0.0) {
            return LayerCrop::whole(w, h);
        }
        let axis = axis.normalize();
        let polar = (axis.y.clamp(-1.0, 1.0) as f64).acos();
        y_lo = y_lo.min((polar - half) / std::f64::consts::PI * h as f64);
        y_hi = y_hi.max((polar + half) / std::f64::consts::PI * h as f64);
        if polar - half <= 0.0 || polar + half >= std::f64::consts::PI {
            all_round = true;
            continue;
        }
        let u = dir_to_equirect_uv([axis.x, axis.y, axis.z])[0] as f64;
        let du = (half.sin() / polar.sin()).min(1.0).asin() / std::f64::consts::TAU;
        x_lo = x_lo.min((u - du) * w as f64);
        x_hi = x_hi.max((u + du) * w as f64);
    }
    let y0 = (y_lo.floor() as i64 - CROP_MARGIN as i64).max(0) as usize;
    let y1 = ((y_hi.ceil() as i64 + CROP_MARGIN as i64).max(0) as usize).min(h);
    let (x0, x1) = (x_lo.floor() as i64 - CROP_MARGIN as i64, x_hi.ceil() as i64 + CROP_MARGIN as i64);
    let (x0, x1) = if all_round || x0 < 0 || x1 > w as i64 || !(x0 < x1) { (0, w) } else { (x0 as usize, x1 as usize) };
    if !(y0 < y1) {
        return LayerCrop::whole(w, h);
    }
    LayerCrop { x0, y0, w: x1 - x0, h: y1 - y0 }
}

/// A mirror layer's summed-area table over its crop (`LayerCrop`), read in the whole layer's texels: the layer's
/// (x, y) is the table's (x - x0, y - y0), and the layer is black outside it (its crop keeps black round its lights).
struct LayerTable {
    sat: SummedArea<3>,
    x0: f64,
    y0: f64,
    w: usize,
    h: usize,
}

impl LayerTable {
    /// The whole layer's width, texels.
    fn width(&self) -> usize {
        self.w
    }

    /// What its table takes in memory, bytes.
    fn bytes(&self) -> usize {
        (self.sat.width() + 1) * (self.sat.height() + 1) * std::mem::size_of::<[f64; 3]>()
    }
}

impl BoxTable for LayerTable {
    fn height(&self) -> usize {
        self.h
    }
    fn box_mean(&self, x: f64, y: f64, rx: f64, ry: f64) -> [f64; 3] {
        self.sat.box_mean(x - self.x0, y - self.y0, rx, ry)
    }
    /// Round the seam when the crop holds the whole turn (a closed room's layer, or lights all round); a crop of
    /// some columns keeps CROP_MARGIN of black at both its sides and nothing lies past them, so its held edge reads
    /// what the whole layer holds round the seam.
    fn box_mean_wrapped(&self, x: f64, y: f64, rx: f64, ry: f64) -> [f64; 3] {
        if self.x0 == 0.0 && self.sat.width() == self.w {
            self.sat.box_mean_wrapped(x, y - self.y0, rx, ry)
        } else {
            self.box_mean(x, y, rx, ry)
        }
    }
}

/// The size step between one nested box (`LOBE_NESTS`) and the next.
const LOBE_STEP: f64 = 1.38;

/// The integral of 2 m (1 - smoothstep(lo, hi, m)) over m from 0: an ellipse whose rim eases from `lo` to `hi` covers
/// pi times this of its half-axes' product.
fn ellipse_area(lo: f64, hi: f64) -> f64 {
    let d = hi - lo;
    lo * lo + d * lo + 0.3 * d * d
}

/// A deck's lobe under the open sky (`MirrorLayer::at`, nested) is r.y of its length wide across, the mirrored ray's
/// height no lower than this (3 degrees: at most 19 times as long as wide).
const OPEN_ACROSS_UP: f32 = 0.052;

/// A deck's lobe of half-angle `spread` round the mirrored ray `r` under the open sky: (across, up). The law of
/// `MirrorLayer::at`: a facet tilted in the plane of the look turns the ray up or down by twice its tilt, one tilted
/// across it sideways by that times r.y, so the lobe is `spread` high and r.y of that wide (never under
/// OPEN_ACROSS_UP). The indoor law (as wide as `spread`, 1 / sqrt(r.y) of it high) read a wet roof's image of a low
/// glow over some 10 by 26 degrees: one flat colour with the towers in front of it averaged away.
fn open_lobe(spread: f32, r: Vec3f) -> (f32, f32) {
    (spread * r.y.max(OPEN_ACROSS_UP), spread)
}

/// The mean of an equirect `table` (its turn `w` texels wide, after `pad`
/// texels of padding) over a lobe round `dir` of half-angles `across`
/// (horizontal) and `up`, radians: a box as wide as the lobe on the sphere,
/// wider in texels toward the poles. A table with no padding (a mirror
/// layer) is read round its seam (`box_mean_wrapped`): held edge texels there
/// split a light's blurred image lying across the seam into a hard-edged
/// bright half (round 5, M2: the Hangar at night's middle row, toward the end
/// wall).
fn lobe_mean(table: &impl BoxTable, dir: Vec3f, across: f32, up: f32, w: f64, pad: f64) -> Vec3f {
    let uv = dir_to_equirect_uv([dir.x, dir.y, dir.z]);
    let h = table.height() as f64;
    let rx = (across as f64 / std::f64::consts::PI) * h / (dir.y.abs().min(0.999) as f64).acos().sin().max(0.05);
    let ry = (up as f64 / std::f64::consts::PI) * h;
    let (x, y, rx) = (uv[0] as f64 * w + pad, uv[1] as f64 * h, rx.min(0.5 * w));
    let m = if pad > 0.0 { table.box_mean(x, y, rx, ry) } else { table.box_mean_wrapped(x, y, rx, ry) };
    vec3f(m[0] as f32, m[1] as f32, m[2] as f32)
}

/// The closest approach of the camera's ray along `d` (unit) to the segment
/// a..b: the ray's distance there, the gap between them, and the rod's
/// surface normal facing the ray. None for a degenerate segment.
fn ray_to_segment(d: Vec3f, a: Vec3f, b: Vec3f) -> Option<(f32, f32, Vec3f)> {
    let u = b - a;
    let uu = u.dot(u);
    if !(uu > 1.0e-10) {
        return None;
    }
    // Minimise |d t - (a + u s)| over t >= 0, s in 0..1.
    let du = d.dot(u);
    let da = d.dot(a);
    let ua = u.dot(a);
    let denom = uu - du * du;
    let mut s = if denom.abs() > 1.0e-9 { (du * da - ua) / denom } else { 0.0 };
    s = s.max(0.0).min(1.0);
    let p = a + u * s;
    let t = d.dot(p).max(0.0);
    let q = d * t;
    let gap_v = q - p;
    let gap = gap_v.length();
    let normal = if gap > 1.0e-9 { gap_v / gap } else { -d };
    Some((t, gap, normal))
}
/// Hybrid studios (2026-11-05): a room's sides open per wall and floor, its real windows, and an old room road.
#[cfg(test)]
mod hybrid_tests {
    use super::*;
    use crate::params::{FloorKind, RoadBeside, RoadParams, RoomSides, OPEN_WALL_NAMES};
    use crate::presets::preset;

    /// The Parking garage's room: 40 x 48 x 3.3 m, the camera 1.2 m up and 2 m north of its middle.
    fn deck() -> RoomParams {
        preset("Parking garage").unwrap().studio.room.unwrap()
    }

    #[test]
    fn a_parking_deck_stands_columns_and_beams_in_the_room() {
        let room = Room::new(&deck());
        // column lines 4 and 12 m either side of the aisle, rows every 8 m from 18 m north to 22 m south; a beam
        // across over each row, a rib along over each line
        let columns: Vec<&Part> = room.parts.iter().filter(|p| p.kind == PartKind::Column).collect();
        assert_eq!((columns.len(), room.parts.len()), (24, 34));
        for c in &columns {
            assert!((c.hi.x - c.lo.x - 0.6).abs() < 1.0e-4 && c.lo.y == room.min.y && c.hi.y == room.max.y, "{c:?}");
            let (x, z) = (0.5 * (c.lo.x + c.hi.x), 0.5 * (c.lo.z + c.hi.z));
            assert!([4.0, 12.0].iter().any(|l| (x.abs() - l).abs() < 1.0e-3) && ((z + 18.0) / 8.0 - ((z + 18.0) / 8.0).round()).abs() < 1.0e-3, "{c:?}");
        }
        assert!(room.has_parts());
        // along the aisle the look passes between the columns and under the beams to the north wall, 22 m off
        let north = room.cast(Vec3f::default(), vec3f(0.0, 0.0, -1.0)).unwrap();
        assert!(north.part.is_none() && north.plane == Some(NORTH) && (north.t - 22.0).abs() < 1.0e-3, "{north:?}");
        // toward the nearest column, 4 m east and 2 m north: its face, turned to the camera, nearer than the wall
        let d = vec3f(4.0, 0.0, -2.0).normalize();
        let hit = room.cast(Vec3f::default(), d).unwrap();
        assert!(hit.part.is_some() && hit.plane.is_none() && !hit.open && hit.t > 3.5 && hit.t < 4.6, "{hit:?}");
        assert!(hit.normal.dot(d) < -0.5 && hit.normal.y == 0.0, "{hit:?}");
        // it hides what stands behind it and nothing in front of it
        assert!(room.hides(d, 10.0) && !room.hides(d, 3.0) && !room.hides(vec3f(0.0, 0.0, -1.0), 21.0));
        // up to the north the look meets the beam over the first row, on the side it shows the camera
        let up = room.cast(Vec3f::default(), vec3f(0.0, 1.0, -1.0).normalize()).unwrap();
        assert!(up.part.is_some_and(|i| room.parts[i as usize].kind == PartKind::Beam) && up.normal.z > 0.9, "{up:?}");
        // a room without them is the box it was
        let plain = Room::new(&RoomParams { columns: None, ..deck() });
        assert!(!plain.has_parts() && !plain.hides(d, 100.0));
        assert_eq!(plain.cast(Vec3f::default(), d).unwrap().plane, Some(EAST));
    }

    #[test]
    fn a_column_never_stands_on_the_camera() {
        // the camera 4 m east and 4 m north of a 20 m room's middle, where a column of its 8 m bays would stand
        let room = Room::new(&RoomParams { width_m: 20.0, depth_m: 20.0, offset_x: 0.2, offset_z: 0.2, columns: Some(RoomColumns::default()), ..RoomParams::default() });
        let columns = room.parts.iter().filter(|p| p.kind == PartKind::Column).count();
        assert_eq!(columns, 3, "four places, the camera's left out");
        assert!(room.parts.iter().filter(|p| p.kind == PartKind::Column).all(|p| !(p.lo.x < 0.0 && p.hi.x > 0.0 && p.lo.z < 0.0 && p.hi.z > 0.0)));
    }

    #[test]
    fn the_painted_band_runs_round_the_columns_and_the_walls() {
        let room = Room::new(&deck());
        let green = |c: Vec3f| c.y > 1.15 * c.x && c.y > 1.15 * c.z;
        let grey = |c: Vec3f| (c.y - c.x).abs() < 0.08 * c.y && (c.y - c.z).abs() < 0.08 * c.y;
        // the nearest column 0.5 m and 2 m over the floor (the camera is 1.2 m up), and the east wall likewise
        for (toward, reach) in [(vec3f(4.0, 0.0, -2.0), 4.2), (vec3f(1.0, 0.0, 0.0), 20.0)] {
            let level = toward.normalize();
            let low = room.cast(Vec3f::default(), (level * reach + vec3f(0.0, -0.7, 0.0)).normalize()).unwrap();
            let high = room.cast(Vec3f::default(), (level * reach + vec3f(0.0, 0.8, 0.0)).normalize()).unwrap();
            let (low_c, high_c) = (room.surface(&low, 0.01).albedo, room.surface(&high, 0.01).albedo);
            assert!(green(low_c), "under the band's top, the paint: {low_c:?}");
            assert!(grey(high_c) && luminance(high_c) > 1.5 * luminance(low_c), "over it, the concrete: {high_c:?} against {low_c:?}");
        }
        // none without columns
        let plain = Room::new(&RoomParams { columns: None, ..deck() });
        let low = plain.cast(Vec3f::default(), vec3f(20.0, -0.7, 0.0).normalize()).unwrap();
        assert!(grey(plain.surface(&low, 0.01).albedo));
    }

    #[test]
    fn puddles_fill_the_floor_from_its_hollows_up() {
        let share = |amount: f32| {
            let (mut water, mut damp, mut n) = (0.0f32, 0.0f32, 0.0f32);
            for i in 0..80 {
                for j in 0..80 {
                    let (w, d) = room_material::puddles(i as f32 * 0.6, j as f32 * 0.6, 0.02, amount, PUDDLE_SEED);
                    assert!((0.0..=1.0).contains(&w) && (0.0..=1.0).contains(&d) && d >= w, "{w} {d}");
                    water += w;
                    damp += d;
                    n += 1.0;
                }
            }
            (water / n, damp / n)
        };
        assert_eq!(share(0.0), (0.0, 0.0));
        let (dry, half, full) = (share(0.1), share(0.5), share(1.0));
        assert!(dry.0 < 0.03, "next to none at 0.1: {dry:?}");
        assert!(half.0 > 0.08 && half.0 < 0.35 && half.1 > 0.5, "a fifth under water and most of it damp at 0.5: {half:?}");
        assert!(full.0 > 0.5 && full.1 > 0.9, "most of it under water at 1: {full:?}");
    }

    #[test]
    fn every_old_open_walls_name_loads_to_the_same_walls() {
        let (t, f) = (true, false);
        let want = [
            ("none", [f, f, f, f]),
            ("back", [t, f, f, f]),
            ("front", [f, t, f, f]),
            ("ends", [t, t, f, f]),
            ("east", [f, f, t, f]),
            ("west", [f, f, f, t]),
            ("sides", [f, f, t, t]),
            ("all", [t, t, t, t]),
        ];
        assert_eq!(OPEN_WALL_NAMES.len(), want.len());
        for (name, walls) in want {
            let room = RoomParams { open_walls: Some(name.to_string()), ..RoomParams::default() };
            assert_eq!(room.open(), walls, "{name}");
            assert!(!room.open_floor(), "{name}: an old file's floor stays closed");
            assert_eq!(room.is_hybrid(), walls.contains(&true), "{name}");
        }
        // `sides`, once written, wins over the old name
        let room = RoomParams { open_walls: Some("all".to_string()), sides: Some(RoomSides { west: true, ..RoomSides::default() }), ..RoomParams::default() };
        assert_eq!(room.open(), [f, f, f, t]);
    }

    #[test]
    fn a_fake_window_alone_is_not_hybrid() {
        let fake = preset("Wooden daylight").unwrap();
        assert!(fake.lights.iter().any(|l| l.gobo.as_ref().is_some_and(|g| g.fill_sky)), "the preset has a window light");
        assert!(!fake.is_hybrid(), "a window light is a fake window");
        let mut real = fake.clone();
        real.studio.room.get_or_insert_with(RoomParams::default).windows = Some(vec![RoomWindow::default()]);
        assert!(real.is_hybrid(), "a real window opens the room");
        let mut open = fake.clone();
        open.studio.room.get_or_insert_with(RoomParams::default).sides = Some(RoomSides { east: true, ..RoomSides::default() });
        assert!(open.is_hybrid(), "an open wall opens the room");
        assert!(!preset("Clear noon").unwrap().is_hybrid(), "a sky is not a studio");
        assert!(preset("Road tunnel").unwrap().is_hybrid() && preset("Bridge").unwrap().is_hybrid());
    }

    #[test]
    fn an_old_room_road_becomes_the_grounds_road() {
        let mut p = preset("Car studio").unwrap();
        let room = p.studio.room.get_or_insert_with(RoomParams::default);
        room.open_walls = Some("ends".to_string());
        room.road = Some(RoadParams { lanes: 3, lane_width_m: 3.25, ..RoadParams::default() });
        p.floor = None;
        let fixed = p.clamp();
        assert!(fixed.iter().any(|f| f == "studio.room.road"), "{fixed:?}");
        let room = p.studio.room.as_ref().unwrap();
        assert!(room.road.is_none());
        assert_eq!(room.open(), [true, true, false, false], "its open walls carry over");
        assert!(room.open_floor(), "it stands on the ground");
        let floor = p.floor.as_ref().unwrap();
        assert_eq!((floor.kind(), floor.lanes, floor.lane_width(), floor.beside()), (FloorKind::Road, 3, 3.25, RoadBeside::Room));
        assert_eq!(floor.beside_color, Some(room.floor));
        assert!(p.is_hybrid());
        assert!(p.clamp().is_empty(), "moved once");
    }

    #[test]
    fn a_real_window_opens_its_panes_and_keeps_its_bars() {
        // the default room: 10 m wide, 12 deep, the camera 1.6 m up in its middle; the window in the back wall (z -6)
        // from 1 m to 3 m above the floor (y -0.6 to 1.4 from the camera), x -1.5 to 1.5: 3 x 2 panes a metre square,
        // bars 10 cm wide at x -0.5 and 0.5 and y 0.4
        let window = RoomWindow { wall: "north".to_string(), along_m: 0.0, sill_m: 1.0, width_m: 3.0, height_m: 2.0, panes_x: 3, panes_y: 2, frame_m: 0.1, ..RoomWindow::default() };
        let room = Room::new(&RoomParams { windows: Some(vec![window]), ..RoomParams::default() });
        let open = |x: f32, y: f32| room.cast(Vec3f::default(), vec3f(x, y, -6.0).normalize()).unwrap().open;
        assert!(open(0.0, -0.1) && open(-1.0, 0.9) && open(1.0, -0.1), "a pane");
        assert!(!open(0.5, -0.1) && !open(0.0, 0.4), "a bar");
        assert!(!open(-1.47, -0.1), "the frame");
        assert!(!open(3.0, -0.1) && !open(0.0, 2.0), "the wall beside and above");
        assert!(!room.cast(Vec3f::default(), vec3f(0.0, -0.1, 6.0).normalize()).unwrap().open, "the other walls stay closed");
        let opening = *room.openings().last().unwrap();
        // (the panes' share of the rectangle, 0.81, times what the glass lets through, 0.88)
        assert!((opening.glass - 0.81 * 0.88).abs() < 1.0e-3, "the panes' share: {}", opening.glass);
        assert!((opening.half.x - 1.5).abs() < 1.0e-4 && (opening.half.y - 1.0).abs() < 1.0e-4);
    }

    #[test]
    fn a_window_light_made_real_stands_where_it_is_seen() {
        // looking at the back wall (6 m off) 0.5 m right of the middle and 0.4 m up, a window 2 x 1 m as seen
        let room = Room::new(&RoomParams::default());
        let d = vec3f(0.5, 0.4, -6.0).normalize();
        let t = vec3f(0.5, 0.4, -6.0).length();
        let (w, h) = (2.0 * (1.0 / t).atan(), 2.0 * (0.5 / t).atan());
        let window = room.window_seen(d, w, h, (4, 2), 0.05).unwrap();
        assert_eq!((window.wall.as_str(), window.panes_x, window.panes_y), ("north", 4, 2));
        assert!((window.along_m - 0.5).abs() < 1.0e-3 && (window.width_m - 2.0).abs() < 1.0e-3 && (window.height_m - 1.0).abs() < 1.0e-3, "{window:?}");
        // its middle 0.4 m over the camera, 2 m over the floor; its sill half its height under that
        assert!((window.sill_m - (1.6 + 0.4 - 0.5)).abs() < 1.0e-3, "{window:?}");
        // the real window opens where the light was seen
        let real = Room::new(&RoomParams { windows: Some(vec![window]), ..RoomParams::default() });
        assert!(real.cast(Vec3f::default(), vec3f(0.3, 0.3, -6.0).normalize()).unwrap().open);
        // the floor, the ceiling and an open wall take none
        assert!(room.window_seen(vec3f(0.0, -1.0, -0.1).normalize(), w, h, (1, 1), 0.05).is_none());
        let open = Room::new(&RoomParams { sides: Some(RoomSides { north: true, ..RoomSides::default() }), ..RoomParams::default() });
        assert!(open.window_seen(d, w, h, (1, 1), 0.05).is_none());
    }
}
