//! A gothic cathedral's interior (plan hdri-cathedral): its windows' stone tracery (`tracery`) and the stained glass
//! in them (`glass`; the designed windows' in `designs`, glazed with `stained`'s kit), each a 2D function in the window's own frame, in metres; the nave's bays and what a ray meets in
//! them (`nave`), the carved sections it marches (`section`) and its stone (`stone`); its light (`light`): the
//! windows as lights (`windows`) and the bounce held in light probes (`probes`); the dust in its air, which shows the
//! sun's beams as shafts (`haze`); and the cathedral as a studio's base, built once for its parameters and looked up
//! from its eye (`scene`).
pub mod designs;
pub mod glass;
pub mod haze;
pub mod light;
pub mod nave;
pub mod probes;
pub mod scene;
pub mod section;
pub mod stained;
pub mod stone;
pub mod tracery;
pub mod windows;
