# Bundled preset manifest

One row per shipped effect document (name, engine, one-line character).
Regenerate the table when the library changes; the seeding module
(src/effects/seed.rs) compiles every row into the vj binary.

**Every document here carries its own shader.** The family's look function
is written out inline in the file, so a preset is a complete forkable unit
an author can rewrite into a new look rather than only re-tune (see
CONTRACT.md, "a document carries its own shader"). The ten `screen` presets
are the exception: that family has no scene pass, its look IS the stage
list — 113_scan_sermon shows what a `screen` document with its own
fullscreen shader looks like.

| file | title | engine | character |
|---|---|---|---|
| 01_fireworks | Fireworks | particles/burst | staggered burst shells, stateless GPU particles. |
| 02_particle_tunnel | Warp Tunnel | particles/tunnel | rings of particles streaming past the camera, |
| 04_galaxy | Galaxy | particles/galaxy | a slow three-armed spiral disc; inner stars orbit faster |
| 09_synthwave | Synthwave Grid | heightmap | the retro terrain flythrough. The grid mesh never |
| 12_wormhole | Wormhole | tunnel | a (3,2) torus-knot tube flown from the inside; neon rings |
| 13_pixel_dissolve | Pixel Dissolve | particles/image | the texture-input demo: every particle carries one pixel of the picture; STYLE adds a tilt-shift band (the old Dissolve Tilt) or a glitch tear on bigger pixels (the old Video Shatter). |
| 14_reactive_relief | Reactive Relief | heightmap | the second texture-input demo: the terrain's height IS |
| 15_acid_bloom | Acid Bloom | lsystem | the shader-hook demo: an L-system dome whose look comes |
| 16_kaleido_video | Kaleido Video | screen | the fullscreen family: no mesh at all. The channel's |
| 17_video_trails | Feedback Corridor | screen | the live content dragged into a rotating zoom |
| 18_video_tiltshift | Video Tiltshift | screen | the miniature look as an effect pass: pyramid blur |
| 20_pulse_wormhole | Pulse Wormhole | tunnel | the binding layer at work on a mesh engine: glow and |
| 22_fern_unfurl | Fern Unfurl | lsystem | the classic asymmetric fern rule, breathing open and |
| 24_crystal_spire | Crystal Spire | lsystem | rigid hexagonal growth: 60-degree angles + rolls, zero |
| 34_sunflower_pulse | Sunflower Pulse | particles/phyllo | phyllotaxis: golden-angle floret spiral breathing on |
| 36_lava_lamp | Lava Lamp | metaballs | the slow one: two-tone blobs rolling around each other, |
| 37_mercury_beat | Mercury Beat | metaballs | hard metal: fast chrome-white blobs SLAMMING wider on |
| 41_lorenz_storm | Lorenz Storm | ribbons/lorenz | ribbons riding the genuine Lorenz attractor ODEs: the |
| 44_laser_scribble | Laser Scribble | ribbons | thin fast acid-green trails tearing through frame, |
| 49_vhs_breakup | VHS Breakup | screen | the degraded-tape look: glitch slices + chroma bleed + |
| 50_mosaic_pump | Mosaic Pump | screen | pixelation whose BLOCK SIZE snaps on the beat (p2 bound |
| 51_uv_maelstrom | UV Maelstrom | screen | the screen-space tunnel warp + a swirl on top: the |
| 52_spectral_smear | Spectral Smear | screen | heavy chroma displacement whose ANGLE sweeps with the |
| 54_beat_salvo | Beat Salvo | emitters | hard techno emitters: a burst SLAMS on every beat, |
| 57_luma_canyon | Luma Canyon | heightmap | the live content EXTRUDED: terrain height is 70% the |
| 58_kaleido_bloom_feed | Kaleido Bloom Feed | screen | the required combined chain over live content: |
| 59_zoom_echo | Zoom Echo | screen | the infinite-zoom feedback corridor: strong zoom feedback |
| 61_golden_meadow | Golden Meadow | firefly | the nature loop at three hours on SCENE: late-sun grass in travelling gusts (stock), the cyan bioluminescent field flashing on the kick (the old Biolume Field), the dark June meadow of fireflies pulled into sync by the bar (the old June Field). |
| 66_vigil | Vigil | firefly | the same firefly engine wearing a sacred mood: flies become |
| 67_ink_loom | Ink Loom | harmonograph | a Victorian harmonograph drawing pale ink in the dark: one |
| 69_pendulum_cathedral | Pendulum Cathedral | harmonograph | the camera stands INSIDE a huge, slowly morphing |
| 70_monastery_spiral | Monastery Spiral | domino | seven hundred ivory dominoes on an Archimedean |
| 79_tile_lagoon | Tile Lagoon | tiles/wave | the live content as a mosaic raft on a slow swell; tiles |
| 80_bar_shatter | Bar Shatter | tiles/shatter | the picture explodes on the downbeat and reassembles |
| 81_conveyor_wall | Conveyor Wall | tiles/conveyor | endless belt: alternate rows stream the image opposite |
| 83_confetti_swarm | Confetti Swarm | flock | additive neon gliders; a predator dives through the swarm |
| 85_pillar_sanctum | Pillar Sanctum | raymarch | infinite hypostyle hall flown down one lane; columns twist |
| 88_corridor_rush | Corridor Rush | raymarch | endless run of rooms; bulkhead doorways yawn open on the |
| 89_beat_lens | Beat Lens | raymarch/optics | glass blobs refract input0 via real Snell rays, bend on |
| 90_ridge_runner | Ridge Runner | mountainjet | alpenglow range streaming under a banking fighter jet, |
| 93_midnight_metropolis | Midnight Metropolis | city/night | realistic night flyover: window grids re-roll per beat, |
| 94_neon_grid_city | Neon Grid City | city/retro | wireframe-neon towers, striped synthwave sun, hot-pink |
| 95_lightcycle_arena | Lightcycle Arena | city/tron | fine-grid floor + ten light-cycle trail walls sweeping |
| 97_pressure_manifold | Pressure Manifold | pipes | hard-techno pipes: the growth front LURCHES on the kick |
| 100_flash_crash | Flash Crash | stockcharts | the red panic: bar-armed crash cascades + a pulse-driven |
| 113_scan_sermon | Scan Sermon | screen/doc-shader | THE PURE-DOCUMENT EFFECT: no engine geometry at all, a
| 191_grid_shift | Grid Shift | grid | the picture cut into square cells that slide with a red and blue split, pushed by a gliding virtual mouse (a hover takes over), beat-fired linear and radial bands, a gradient wipe, or a turbulent field; the trail lives in a one-texel-per-cell history sim. |
| 218_extrude | Extrude | tiles/relief | the picture stands off the wall: each tile pushed by its own |
| 219_tile_jitter | Tile Jitter | tiles/hook | beat-quantised hashed throw and spin that settles before the |
| 220_plane_grid | Plane Grid | tiles/hook | a wall of big planes, each turning on its own hashed axis at |
| 221_card_grid | Card Grid | tiles/hook | a rack of cards; once a bar a staggered wave of half-turns |
| 222_freeze | Freeze | screen/hold | the frame stops dead and re-grabs every two beats; GRAB is a |
| 223_time_slice | Time Slice | screen/hold | scanline bands each on their own delay, the boundary raking down once a beat; AXIS stands it on its end as vertical strips catching up in hashed order under a glitch tear (the old Strip Delay). |
| 225_video_tunnel | Video Tunnel | tunnel/drape | the clip IS the bore wall, mirrored around the seam, beat |
| 226_video_torus | Video Torus | tunnel/drape | the same drape on a plain ring; the clip comes round again |
| 260_spectrum_bar_field | Spectrum Bar Field | screen/audio | THE AUDIO REFERENCE: log-frequency bars from audio_fft,
| 261_radial_spectrum_bloom | Radial Spectrum Bloom | screen/audio | the bar field bent into a circle; the ghost rings behind
| 262_oscilloscope_ribbon | Oscilloscope Ribbon | screen/audio | audio_wave as a lit ribbon; the trail copies read the
| 263_waveform_tunnel | Waveform Tunnel | screen/audio | radius IS time: rings of older audio flying out past the
| 264_spectrum_sea | Spectrum Sea | screen/audio | the spectrogram HISTORY as a lit landscape — frequency
| 265_level_pulse_rings | Level Pulse Rings | screen/audio | every kick of the last five seconds still travelling; the
| 266_spectro_kaleido | Spectro Kaleido | screen/audio | the audio texture read on BOTH axes and folded into a
| 267_bass_warp_drape | Bass Warp Drape | screen/audio | THE CONTENT ONE: live deck video pumped by the low end,
| 268_spectrogram_curtain | Spectrogram Curtain | screen/audio | the analysis shown almost raw — the waterfall it is,
| 269_band_lattice | Band Lattice | screen/audio | a wall of level lamps: across = band, down = how long
| 270_harmonic_petals | Harmonic Petals | screen/audio | a flower whose outline IS the spectrum, with four older
| 271_scope_horizon | Scope Horizon | screen/audio | the waveform as a coastline with its own reflection,
| 273_spectrum_ring | Spectrum Ring | spectrum/ring | lit 3D bars around the live waveform, peak caps holding and falling, a bass punch. |
| 274_vector_scope | Vector Scope | scope/xy | the waveform as a phosphor beam phase portrait, morphing to polar over the bar. |
| 275_spectro_ridges | Spectro Ridges | spectrogram/lines | three seconds of spectrum as occluding ridge lines rolling at you (the pulsar plot, live). |
| 276_spectro_flyover | Spectro Flyover | spectrogram/surface | a neon wire landscape of sound flowing toward the camera, newest row flashing on the beat. |
| 277_laser_show | Laser Show | lasers/top | six truss heads throwing beam fans through haze, pattern changes every two bars, downbeat punch. |
| 278_geo_jewels | Jewel Mandala | screen | an endless zoom through a mandala of eight-point stars. |
| 279_geo_kifs | Fractal Rose Window | screen | a kaleidoscopic IFS flower: fold the plane into mirrored wedges, then seven times over fold, turn, scale and shift it. |
| 280_geo_lotus | Lotus Engine | screen | a mandala of vesica-piscis petals, five rings deep. |
| 281_geo_moire | Kick Moire | screen | op-art from two plain gratings. |
| 282_geo_sacred | Sacred Cuts | screen | four figures of sacred geometry, one per bar, cut hard on the downbeat: the Flower of Life (nineteen circles on a triangular lattice), Metat |
| 283_geo_whirl | Polygon Whirl | screen | the old "whirl" figure: a polygon, a copy of it turned a little and shrunk until its corners touch the first one's edges, and again, thirty  |
| 284_demo_copper_cracktro | Copper Cracktro | screen | the 1989 cracktro screen, rebuilt as one pixel function: three parallax star layers, eight copper raster bars rolling in a sine carousel, a  |
| 285_demo_plasma | Amiga Plasma | screen | the oldest demo effect there is, done honestly: four sine fields summed, looked up in a 32-colour palette with an ordered (Bayer) dither, on |
| 286_demo_rotozoom | Disco Rotozoom | screen | the Future Crew-era rotozoomer, spinning and zooming an endless dance floor of equaliser discs. |
| 287_demo_tunnel | Spectro Tunnel | screen | the classic demoscene texture tunnel (angle / 1-over-r lookup, bent by a wandering vanishing point), papered with chunky tiles that are LIT  |
| 288_demo_twister | Twister Trio | screen | the Amiga "twister": a square bar spun along its length so each scanline sees the prism at a different angle, faces drawn only where they tu |
| 289_demo_vector_balls | Vector Balls | screen | the 1990 "vectorballs" routine: a swarm of chrome balls holding a 3D formation (cube lattice, sphere, wave ring, double helix), rotating, an |
| 290_beat_colonnade | Beat Colonnade | screen | the song's grid built as architecture and walked through in time. |
| 291_chroma_spiral | Chroma Spiral | screen | the spectrum wound so that MUSIC lines up. |
| 292_phosphor_vectorscope | Phosphor Vectorscope | particles | the waveform drawn the way a lab X-Y scope draws it: the beam goes where the signal says, x = s(t), y = s(t - PHASE), and the P31 phosphor r |
| 293_reference_analyser | Reference Analyser | screen | the high-end hi-fi rack unit, done straight. |
| 294_spectral_waterfall | Spectral Waterfall | screen | four seconds of sound as a mountain range seen in perspective, drawn the way a plotter would: ruled spectrum lines, one per 85 ms, each hidi |
| 295_spectrum_corona | Spectrum Corona | screen | the spectrum as a sun. |
| 296_aurora_lake | Aurora Lake | screen | a still night over a mountain lake; the aurora hangs in curtains above the ridge and doubles in the water. |
| 297_carved_range | Carved Range | screen | a dusk flight down a valley whose walls ARE the music. |
| 298_ember_mountain | Ember Mountain | screen | a volcano at night, seen across a cooling lava field. |
| 299_glow_garden | Glow Garden | lsystem | a ring of bioluminescent plants on a black sea floor, growing and ungrowing over sixteen beats. |
| 300_slow_storm | Slow Storm | screen | a supercell rolling over a dark plain, seen in slow motion. |
| 301_swell_sun | Swell Sun | screen | open ocean at golden hour. |
| 302_flow_spectral_currents | Spectral Currents | simswarm | a river of the spectrum. |
| 303_flow_spin_galaxy | Spin-Up Galaxy | simswarm | a two-armed spiral of 25k stateful stars whose rotation is REAL, integrated velocity: the music's loudness sets the target spin, a velocity  |
| 304_flow_starling_tide | Starling Tide | simswarm | twenty thousand stateful starlings (simswarm: pos/vel/age live in a float texture, real momentum). |
| 305_flow_suminagashi | Suminagashi | fluid | "floating ink", the Japanese paper-marbling art, as a live stable-fluids sim (engine "fluid"). |
| 306_flow_transient_forge | Transient Forge | simswarm | sparks that exist only because the music hit. |
| 307_light_afterglow | Afterglow | screen | the view from the middle of the crowd with the camera racked out of focus: the whole light show dissolves into bokeh. |
| 308_light_blinder_wall | Blinder Wall | screen | the back wall of a festival stage: 32 two-lamp tungsten blinders in an 8 x 4 grid, run like a lighting desk runs them. |
| 309_light_laser_fan | Laser Fan | screen | two show lasers at the foot of the stage fanning razor beams up through a haze sheet. |
| 310_light_laser_tunnel | Laser Tunnel | screen | standing inside a laser cone: a ring of beams converges on a vanishing point in front of you while smoke rings rush past. |
| 311_light_moving_heads | Moving Heads | screen | a club lighting rig seen from the floor: fourteen moving heads on a truss throw volumetric beams down through drifting haze. |
| 312_light_neon_tubes | Neon Tubes | screen | a forest of hanging LED/neon tubes receding in three rows over a wet black floor. |
| 227_spin_cube | Spin Cube | videomesh/box | the live video wrapped onto one big tumbling cube, edges flashing on the beat. |
| 228_inside_cube | Inside Cube | videomesh/box | the camera INSIDE a video room: six walls play the clip, seams glow in tempo. |
| 229_cube_grid | Cube Grid | videomesh/box | a 6x6 wall of cubes, each carrying its cell of the picture; a staggered flip wave runs once a bar. |
| 230_video_box | Video Box | videomesh/box | five video-faced boxes on a slow carousel, each tumbling at its own hashed rate. |
| 231_mirror_ball | Mirror Ball | videomesh/sphere | the clip quantised into facet tiles on a revolving ball, glitter re-rolled on quantised time. |
| 232_video_torus_3d | Video Torus 3D | videomesh/torus | the clip wrapped around a fat revolving ring, a hot highlight chasing it once per beat. |
| 233_star_prism | Star Prism | videomesh/star_prism | a five-point star slab: both faces play the clip, the side band runs beat-pumped neon. |
| 234_octa_star | Octa Star | videomesh/octahedron | eight flat video facets meeting at hard edges, per-face palette tints, nose-over wobble. |
| 235_octa_ring | Octa Ring | videomesh/octahedron | ten small video octahedra on a carousel, tumbling on hashed axes. |
| 236_corridor | Corridor | videomesh/corridor | endless flight down a square video duct; a light-line sweeps each segment in beat time. |
| 237_maze_run | Maze Run | videomesh/corridor | the corridor with every segment rolled a hashed quarter-turn — a twisting funhouse run. |
| 238_blimp | Blimp | videomesh/capsule | a fat video airship cruising a bounded figure, clip wrapped end to end. |
| 239_sphere_relief | Sphere Relief | videomesh/sphere | the clip EXTRUDED off a globe: bright passages grow mountains (vertex luma relief), PUMP gains it. |
| 240_beam_fan | Beam Fan | videomesh/grid | twelve thin video beams fanning through one centre, each carrying its band of the clip. |
| 241_slat_depth | Slat Depth | videomesh/grid | the picture sliced into sixteen slats that swim in depth on a travelling wave, image kept readable. |
| 242_trans_ball | Ball | videomesh/sphere | TWO-DECK transition: the outgoing picture curls into a ball and rolls away while deck B dissolves in underneath. |
| 313_wave_line | Wave Line | text/line | the console's TEXT field as extruded letters riding a travelling sine, two-tone caps split by a boundary that sweeps the line. |
| 314_text_tunnel | Text Tunnel | tunnel/drape | the sung lyric as a ticker strip papered on the bore of a knotted tube (`input0: "text"`). |
| 315_voxel_sculpt | Voxel Sculpt | text/voxel | the title as a block of cubes; the waste chips away on the grow sweep and a new title morphs the cubes over. |
| 316_chrome_round | Chrome Round | text/line | heavy chrome letters with a four-ring round bevel, turning slowly under a faked studio reflection. |
| 317_jelly_floor | Jelly Floor | text/line | neon letters hopping onto a glossy floor on every beat, squashing and wobbling, their reflections showing through. |
| 318_letter_flip | Letter Flip | text/line | the sung line as a squad of letter slabs doing flip drills: a new formation and axis every bar, rocking between drills. |
| 319_cascade_drop | Cascade Drop | text/block | each new lyric line drops in row by row with a back-ease overshoot and lands white-hot on the next downbeat. |
| 320_scatter_bar | Scatter Reassemble | text/line | the TEXT field blown apart on each downbeat, letters tumbling hot and cooling as they home by beat four. |
| 321_typewriter | Typewriter | text/block | the next lyric typed ahead of the singer a character per sixteenth, green phosphor fading to white, blinking caret. |
| 322_gymnast | Gymnast | videomesh/ribbon | the words printed on a satin ribbon trailing a tip that runs a random 3D spline, curling round its line of travel, flicked on every beat. |
| 323_letter_field | Tilting Sheet | text/line | the line repeated row under row into a sheet that a diagonal wave lifts, slides and tilts, one colour per row. |
| 324_string_pluck | String Pluck | text/line | the TEXT threaded on a glowing string that every beat plucks: the kick rings the fundamental, the snare a harmonic. |
| 325_boost_punch | Facet Slam | text/line | deep white-faced letter slabs with patchwork segment-coloured sides, slammed from a point sweeping the word each bar. |
| 326_crash_drop | Tip Box | text/block | letters shut in a box that tips every bar fall to the new floor, bounce and pile in reading order; the floor kicks. |
| 327_snap_cut | Snap Cut | text/line | one big word at a time jumping between hashed poses on every beat with no tween, colours swapping on each cut. |
| 328_ribbon_flow | Horizon Rows | screen/text | rows of the line shrinking geometrically toward a centre horizon from both edges, scrolling with parallax, breathing. |
| 329_ticker_tape | Ticker Tape | text/line | the lyric window as one crawling tape over a slate band, diamonds between lines, amber at the centre marker. |
| 330_teleprompter | Teleprompter | text/line | the lyric window on a tilted plane: the current line big and facing you, sung lines climb away dimming, a cyan wipe. |
| 331_star_crawl | Star Crawl | text/block | the sung line as a yellow block receding up a steep plane into the dark, one line per bar; bass drops the horizon. |
| 332_word_cloud | Word Cloud | text/cloud | every sung word drifting in pastel tints, a share rerolled each beat, one word per beat coming forward. |
| 333_letter_ring | Lantern Rings | text/ring | six counter-rotating rings of extruded letters; a per-letter wave pushes and rolls them, a ring wave swells a dome. |
| 334_text_wheel | Text Wheel | text/line | twenty copies of the title as mill-wheel paddles clicking one slot per beat, lit top to bottom, shoved back by bass. |
| 335_cascade_rain | Pouring Columns | text/line | each letter a column of its own copies in light/dark cells that swell and shrink as a wave pours through the block. |
| 336_shine_sweep | Ray Slice | screen/text | words sliced into radial light dashes rippling out from a drifting centre once a bar, each dash in its palette colour. |
| 337_flash_word | Flash Word | text/line | sung words strobing one per beat as fill, outline or inverted frames, an off-beat sub-flash and black in between. |
| 338_chrome_text | Chrome Text | text/line | the title in deep polished chrome with a horizon riding the bar and a springy kick on every beat, thrown harder by the bass. |
| 339_karaoke_sweep | Karaoke Sweep | text/line | the sung line in white with a hot-pink wipe cutting through the letter under the singer; sung letters rise and bob. |
| 340_clock_flip | Clock Drop | text/line | wall-clock digits on a shelf: changed ones fall in, slam and bounce, the rest stand shaken; a sweeper runs each second. |
| 341_date_stamp | Date Stamp | text/ring | the date round two rubber-stamp rings in patchy red ink on cream; the rings step a letter a beat, slam each phrase. |
| 342_title_card | Title Card | text/block | the song title as an opening card: cream letters spring in, hold with a gold running stroke, lift away. |
| 343_scramble_decode | Scramble Decode | text/line | the next lyric line arrives as cyan junk glyphs that flicker, then lock white letter by letter, left to right. |
| 344_pow_burst | Impact Cloud | text/line | red comic letters in a halftone impact cloud whose outline bulges away from a blast point that moves every bar. |
| 345_badge_seal | Badge Seal | text/ring | the title round a serrated gold emblem with a pulsing red centre; turns once a bar, coin-flips and inverts each phrase. |
| 346_bpm_readout | BPM Readout | text/line | the tempo as a huge extruded orange number with a small BPM tag, pumping on the beat, four cyan dots walking the bar. |
| 347_rss_ticker | Headline Ticker | text/line | feed headlines crawl right to left over a thin lit band, a new one every 8 beats (needs work: `rss:` is a placeholder url, set a real feed; until then it shows its `text:` line). |
| 348_chat_wall | Chat Wall | text/block | the chat transcript rolls up a monospaced terminal wall a line every two beats, the newest lines burning brightest. |
| 349_book_lines | Book Lines | text/block | a random line of a text file types itself one letter per sixteenth, each fresh key punched forward and glowing (the sample text ships in the app). |
| 350_word_dice | Word Dice | text/line | one huge random word per beat, thrown into a new hashed size, place and tilt with a hard cut (the sample text ships in the app). |
| 351_matrix_rain | Matrix Rain | text/grid | a 24 x 14 field of random glyphs seen from above, green streams of light with white-hot heads running down its columns (the sample text ships in the app). |
| 352_matrix_zoom | Matrix Zoom | text/block | eight sheets of glyphs rush at the camera one per beat, each turned its own way, flaring as they pass the lens (the sample text ships in the app). |
| 353_text_cylinder | Text Cylinder | videomesh/sphere | the title printed in stripes round a spinning drum; rows glide or click a glyph per kick, a bass wave bulges it. |
| 354_text_globe | Text Globe | videomesh/sphere | the TEXT field in latitude bands round a tilted globe; turns once a bar, reverses on the snare, punches in on the kick. |
| 356_text_flag | Pleat Banner | videomesh/sphere | a striped banner of text rows folding into crisp paper pleats that snap one notch along on every beat. |
| 357_ribbon_twist | Switchback | videomesh/spiral | three standing ribbons on stepped switchback paths, text stepping along each beat, leaning in a slow wave. |
| 358_cylinder_band_ticker | Marquee Ring | videomesh/sphere | inside a ring of amber lamps, lyric-window lines tick round as a dot-matrix marquee, one lamp per sixteenth. |
| 360_terrain_text | Terrain Text | heightmap/drape | the title tiled at an angle down a jagged spectrogram landscape; bass lifts the range, the kick shoves the type. |
| 362_glass_torus_text | Glass Torus | screen/text | the title set round a ring behind a tumbling glass torus that bends, doubles and colour-fringes the letters. |
| 363_particle_dissolve | Particle Dissolve | particles/burst | the sung line in 16k points; beat three blows them off the letters into cyan sparks that spring home by the downbeat. |
| 364_text_stripes | Text Stripes | screen/text | the TEXT field in stacked left/right rows, alternate rows inverted, corrugated by a wave; they realign on the downbeat. |
| 365_danger_band | Tear Zone | screen/text | two still lines of type torn into hot triangular shards by a roaming tear zone that flares wider on every hit. |
| 366_slice_glitch | Slice Glitch | screen/text | the TEXT field in sliding slices with RGB split and negative dropouts; clean on the downbeat, bursting on the snare. |
| 367_kaleido_letters | Kaleidoscope | screen/text | a sung word folded into a rainbow type mandala; turns a wedge per bar, the wedge count steps by bar, the zoom pumps. |
| 368_ring_stir | Ring Stir | screen/text | a sung word across nested rings, stirred each beat: twist, rebound, settle, staggered outward; the kick jolts the rim. |
| 369_led_ticker | LED Ticker | screen/text | a lyric-window line on a black sign of amber LEDs with bleed and dead lamps; ticks per sixteenth, flashes on the beat. |
| 370_voxel_burst | Voxel Burst | text/voxel | sung words built from cubes blow apart on every downbeat and reassemble before the bar ends, tinted by layer. |
| 371_voxel_wave | Voxel Wave | text/voxel | the TEXT field built from cubes heaving on a travelling wave, front layer lit, the old text's cubes flying to the new. |
| 372_voxel_morph | Voxel Morph | text/voxel | flat pixel-letter lyric lines that morph square by square along arcs every four beats, new squares flashing. |
| 373_gold_ogee | Gold Ogee | text/line | the song title cast in gold with a six-ring ogee edge, turning under an orbiting camera, highlights flaring on the beat. |
| 374_neon_tube | Neon Tube | text/line | the sung line as a flat neon sign: letters somersault on their beat and buzz out with the energy of the music. |
| 375_glass_slab | Glass Slab | text/line | the title in thick cove-bevelled glass laid over the channel video, which fills the frame and bends through the letters; a fresnel rim and a wobble on the beat. |
| 376_soft_plastic | Soft Plastic | text/block | pastel toy letters with stepped edges drop in each bar and land with a rubbery bounce, lit like plastic. |
| 377_holo_foil | Holo Foil | text/line | the sung line in holographic foil whose rainbow slides with each letter's tilt on the wave and steps round per bar. |
| 378_puffy_pop | Puffy Pop | text/line | the TEXT field as fat inflatable round-edged letters that blow up on the kick and breathe down between beats. |
| 379_glass_floor | Glass Floor | text/line | chrome title letters hop once per beat onto a clear glass floor that ripples in rings and holds their reflections. |
| 380_neon_stage | Neon Stage | text/line | the neon sung line turning on a stage whose floor lights up as a spectrum equaliser in front of the letters. |
| 381_karaoke_ink | Karaoke Ink | screen/text | the sung line full width, sung words burning gold and words to come waiting blue, a glowing edge moving word by word. |
| 382_endless_knot | Endless Knot | videomesh/knot | the TEXT field crawling along a turning knot, far loops fading. |
| 383_swirl_globe | Swirl Globe | videomesh/sphere | the TEXT field tiled over a globe, rows skewed into a swirl. |
| 384_twisted_bar | Twisted Bar | videomesh/box | the TEXT field scrolling along a bar wrung like a towel. |
| 385_relax_wave | Relax Wave | videomesh/grid | the TEXT field on a soft sheet, a slow diagonal swell through it. |
| 386_donut_stack | Donut Stack | videomesh/torus | ten text rings down a dark tunnel, lit by coloured lamps. |
| 387_spiral_tube | Spiral Tube | videomesh/spiral | the TEXT field down a coiled tube, swelling per kick. |
| 388_cube_room | Cube Room | videomesh/box | inside a room papered with text bands that drift and turn. |
| 389_waterfall | Waterfall | videomesh/grid | slanted text rows sliding down a crumpled sheet at two speeds. |
| 390_stripe_knot | Stripe Knot | videomesh/knot | striped text round a lit (2, 5) knot, jumping a band per beat. |
| 391_band_stack | Band Stack | text/line | eight fat meandering bands stacked diagonally, each with its own shadow, letters riding and tilting with the band. |
| 400_frame_tunnel | Frame Tunnel | screen/text | a tunnel of lettered hexagonal frames flying at the eye, pinching and twisting into the depth, shaking on the beat. |
| 401_glide_ribbon | Glide Ribbon | videomesh/grid | a lit ribbon snaking along a living three-part curve, three lanes of words gliding on it, the middle stepping per beat. |
| 402_badge_units | Badge Units | screen/text | an emblem of lettered bands (arcs, a ring, a racetrack, an orbit passing behind, a sheared strip) built each phrase. |
| 403_sticker_pile | Sticker Pile | text/line | still words whose own letters pile up round them like stickers, shoved outward on each hit, swept away each phrase. |
| 404_shear_poster | Shear Poster | text/block | a centred poster of words and spliced marks; some words throw themselves into a hard italic each slot, then stand up. |
| 405_letter_snap | Letter Snap | text/line | letters shoot out of the depth stretched and slanted, snap flat into the line, settle, lift and blink out. |
| 406_halo_director | Halo Director | text/line | beat-cut scenes (a halo ring in depth, shutter slats, twisting bands, an offset stack) come and go with strobe swaps. |
| 409_pose_crest | Pose Crest | text/block | lines snap between random poses (arch, bow-tie, fan, lean, zigzag, stairs) every two beats in a breathing crest. |
| 410_facet_toss | Facet Toss | text/line | deep isometric letter slabs tossed into random three-axis tumbles each bar, flashing patchwork facets, folding home. |
| 411_line_rise | BIG STACKS | text/block | big stacked statements built line by line; five forms: a rising condensed lockup, a shuffled build over outline rows, a giant build out of a red post, the classic shuffle, a red marker block. |
| 413_spacing_land | Spacing Land | text/block | a sixteen-beat credit lockup: red chevrons fly through, the title rises word by word, the byline types on and off. |
| 415_flip_halo | Flip Halo | text/ring | a sixteen-beat halo of thick letters that flip up, ripple through full-turn flip waves and flip away. |
| 416_wave_wall | WARPS | screen/text | type printed on something that bends; ten forms: a cloth wall of words, a word disc, a wobble field, type melt, a swell stack, a lens wall, a warp tunnel, a wall folded over crystal peaks, a field crawling through a leaning crease, a field wound by drifting eddies. |
| 418_glitch_stamp | GLITCH | text/line | a word broken by glitches; seven forms: a stamped word swapped like an accordion, a box glitch, a decode flicker, a glitched turning line, a shuffled grid, a tilted wall whose letters roll like reels, a wall of poster cards melting under glossy drops. |
| 419_band_drum | DRUMS | videomesh/sphere | text round turning drums; nine forms: a band drum, a banded drum, a tumbling drum, twisting slabs, a wall of drum columns, slot-machine word reels, the inside of a drum of rings, counter-turning rollers, a receding row of banded cylinders. |
| 420_word_grid | WALLS | screen/text | full-frame walls of repeated text; eight forms: a word grid, a column wave, a pattern field, split columns, a folded wall, a slant sweep, a shutter wall, a tracking wave. |
| 421_outline_echo | ECHOES | screen/text | a word trailed by copies of itself; ten forms: an outline echo, an echo stack, a layer wave, a layer vortex, a mirror flip, a letter smear, a level meter of echo columns, a word stomping out of a trail of footprints, a word bouncing with a staircase of keylines, a paddle wheel of mirrored cards. |
| 422_ring_band | RINGS | videomesh/torus | type round a ring; seven forms: a tipped band printed outside and mirrored inside, a coil of loose letters, two linked rings, crescent tubes, an impossible triangle, a ribbon ring that curls over like a breaking wave, nested gimbal rings tumbling on separate axes. |
| 423_twist_ribbon | TWISTS | text/line | the line carried on a twisting form; ten forms: a twisting ribbon loop, a stack of rolling bands, one word on a wringing bar, two crossed bars rolling, a slatted band receding on a diagonal, a drum wrung like a towel, a sea of rolling bars, rollers riding a wave on a dark floor, a double helix of tapes, a satin helix ribbon. |
| 425_vortex | VORTEX | screen/text | whirls of type pouring into an eye; ten forms: a ball wrapped in a spiral of type, a whirlpool of word arms, a starburst of spokes, a whirlpool of loose letters, a funnel of word rings, a storm cloud of letters, nested triangles of type, a turning target, a folding fan of blades, a telescope of lettered tubes. |
| 426_wave_walls | WAVE WALLS | screen/text | walls of type that wave, roll and fold; six forms: rows above a waterline with their reflection, zebra bands climbing inside a turning tube, slanted rows under a travelling swell, a hanging banner of rollers, one word across folding pleats, a tower of drums seen from below. |
| 428_shatter_out | SLICES | text/line | a word cut into pieces; nine forms: shatter out, a fracture reveal, a slice stack, a strip warp, a strip split, a mirror zoom, a ridge plot of rising letters, letters rising out of a tilted field of lines, an equaliser wall of blocks. |
| 429_trails | TRAILS | screen/text | a word dragging a trail of its own past; four forms: a swipe trail with a red and grey fringe, letters smearing into ribbed extrusions, a long ribbon of copies receding into depth, a word travelling a diamond with a lattice of contours. |
| 430_stack_titles_ii | STACK TITLES II | screen/text | one title stacked in rows of itself, built up, held and taken down; ten forms: rows turning like blinds, rows sprouting out of a red word, a floor pushing rows up, a pull back from huge letters, a leaning staircase, rows standing on rippling waterlines, letters breaking off their shelves, a field of rows gathering in, rows opening out of the centre line, copies sliding down from behind the word. |
| 431_letter_titles | LETTER TITLES | screen/text | title phrases built letter by letter; six forms: letters swooping left out of a small copy trailing grey echoes, a word typed into a ruled ledger as the camera steps back, dim rows switching on letter by letter, a title hoisted on crane cables into a tower of itself, a tower of outlined letters filled like glasses, letters zooming down from giant slivers into tall cells. |
| 432_band_tunnel | TUNNELS | videomesh/corridor | flights down tunnels of type, the words travelling left; seven forms: a diamond tunnel of sliding type bands, a corridor fly-through, nested lettered frames, a title thrown round the frame over a coiling tunnel of its echoes, a tiled square tunnel the camera somersaults through, a twisting square shaft of word rings, a snaking round tunnel of rings. |
| 433_spiral_bands | BLOCKS | videomesh/box | words on solid blocks; seven forms: a flight of lettered stairs, a turning cube of gridded sheets, a tumbling cube with a spiral trail, a ruled pillar seen from below, an invisible cube of letters, a letter board of turning cubes, the inside of a lettered cube. |
| 434_wave_rows | Wave Rows | screen/text | rows of text on streamers tied to a pole, rippling out from it on the beat, alternate rows crawling opposite ways. |
| 435_flags | FLAGS | videomesh/grid | type that waves like cloth; two forms: a satin flag on a pole, a flag-shaped stack of waving rows. |
| 436_ring_sets | RING SETS | videomesh/torus | arrangements of many rings of type; four forms: a grid of glossy rings pulsing from a moving centre, small rings orbiting and somersaulting through a big one, a stack of bracelets seen from above, an interlaced chain of links. |
| 437_plus_bars | PLUS BARS | videomesh/grid | plus signs made of printed bars; two forms: a chunky plus of printed belts that thumps like a heart, a plus built bar by bar as printed bars drop into place. |
| 440_panorama_wall | SPHERES | videomesh/sphere | text round spheres; three forms: a banded text sphere, a sphere in a lattice of spheres, opening rings. |
| 467_screen_bounce | LOOPS | text/line | whole-screen loops; two forms: a box of words bouncing round the frame, a winding road of text whose bends slide past each other. |
| 468_text_truchet | Text Truchet | screen/text | Truchet tubes and ribbons lettered along every strand; four forms: cells, flow, inside out and hexagons. |
| 469_flat_truchet | Truchet | screen/text | red Truchet ribbons with the line flowing along every strand; seven forms: flat, spiral, tunnel, sphere and cube, inside and out. |
| 473_knot_line | Knots | videomesh/knot | the line on a square tube tied into a knot, crawling on the beat while the knot spins and rocks; eleven knots. |
| 474_flip_stack | FLIPS | videomesh/box | words on cards, slabs, tiles and sheets that turn over; eight forms: a flip stack of square drums, spiral bars, a card cascade, a bending sheet, a split-flap board, spines of spinning blocks, toppling dominoes, an hourglass of slabs. |
| 482_page_curl | Page Curl | text/block | a red heading over two paragraphs whose lines unroll from a scroll and peel away line by line, the curl from below, behind or in front. |
| 484_stretch_bounce | Stretch Bounce | text/line | thin wide letters on floor bars that spring up one by one into tall heavy letters, kick on the beat and relax back. |
| 486_tape_roll | TAPES | videomesh/grid | printed tapes and ribbons; nine forms: a roll paying out a printed strip on the floor, a pile of crossing strips, a tornado ribbon funnel, a film tape yanked into a red gate, barrier tapes strung across a dark room, curled ribbons hanging in depth, a row of bouncing paper springs, a printer roll feeding words along the floor, a field of tape loops in perspective. |
| 492_stack_titles | STACK TITLES | screen/text | title phrases built from stacked rows of a word; ten forms: grow, squeeze, cascade, spin, drain, slice, stretch cut, square spiral, a roll board of split windows, a stack that cracks and crumbles on the beat. |
| 495_word_lockup | Word Lockup | text/block | a sentence landing word by word into a growing lockup while the camera rolls, pans and pushes between lockups. |
| 496_fibers | Fibers | screen/text | square red and white tubes lettered along every strand, in nine shapes: bundle, road of tubes, pipes, ropes, wound cable, linked rings, bending slabs, fibre layers and wavy ribbons. |
| 720_time_sweep | Time Sweep | screen/ring | the picture on a gradient of time, one edge live and the far edge up to four seconds back; a ramp, a mirror, live edges, a running wave or interleaved stripes, at any angle, smooth or in flat bands. |
| 721_time_rings | Time Rings | screen/ring | time by distance or angle round the middle: rings, a ripple launched on every beat, clock hands, a spiral or a diamond, each also flipped (the past in the middle), smooth or in flat bands. |
| 722_time_melt | Time Melt | screen/ring | every patch on its own delay: a drifting soft field, drifting cells, a mosaic re-picked on every beat, or the picture's brightness (bright parts lag), each also flipped, smooth or in flat bands. |
| 723_time_wipe | Time Wipe | screen/ring | a gradient wipe from the lab drives the time: what it reaches first stays live, what it reaches last is up to four seconds back, so any shape wipe cuts the picture into moments in its order; picked by name (top to bottom without one), smooth or in flat bands, flipped, its live front shifted along the wipe by hand. |
| 501_trans_heart | Heart | transition/gl | deck B opens through a heart that grows out of the middle of deck A, point down, until it swallows the frame. (gl-transitions, gre, MIT) |
| 502_trans_star_wipe | Star Wipe | transition/gl | deck B opens through a five-point star that grows out of the middle of deck A, its outline traced by a thin white border that runs just ahead of it. (gl-transitions, Ben Lucas, MIT) |
| 504_trans_polar_function | Polar Function | transition/gl | deck B grows out of the middle of deck A inside a flower whose outline is the polar curve r = (cos(n a) + 4) / 4. (gl-transitions, Fernando Kuteken, MIT) |
| 505_trans_polka_dots | Polka Dots Curtain | transition/gl | deck B comes in through a grid of polka dots that swell out of the bottom-left corner. (gl-transitions, bobylito, MIT) |
| 506_trans_circle_crop | Circle Crop | transition/gl | the classic iris out and in through black; SHAPE turns the circle into a rectangle (the old Rectangle Crop). (gl-transitions, fkuteken and martiniti, MIT) |
| 508_trans_bow_tie | Bow Tie | transition/gl | two triangles of deck B stab in from opposite edges of deck A, points first, widening until they meet in the middle as a bow tie and fill the frame. (gl-transitions, huynx, MIT) |
| 509_trans_bow_tie_split | Bow Tie Split | transition/gl | a two-act bow tie. (gl-transitions, KMojek, MIT) |
| 510_trans_squares_wire | Squares Wire | transition/gl | the frame is a grid of squares, and deck B grows in each one from its centre out as a soft front sweeps across the frame diagonally (from the upper left toward the lower right), so mid-way the frame is a wire mesh of shrinking deck A lines. (gl-transitions, gre, MIT) |
| 511_trans_wind | Wind | transition/gl | deck B blows in from the left in ragged streaks. (gl-transitions, gre, MIT) |
| 512_trans_window_blinds | Window Blinds | transition/gl | a crossfade seen through venetian blinds. (gl-transitions, Fabien Benetou, MIT) |
| 513_trans_undulating_burn_out | Undulating Burn Out | transition/gl | deck B burns out of the middle of deck A inside a ring whose edge wobbles in thirty lobes, the wobble swelling as it grows. (gl-transitions, pthrasher, MIT) |
| 514_trans_static_wipe | Static Wipe | transition/gl | a hard wipe from the top down, deck B behind it, with a band of TV static riding the edge. (gl-transitions, Ben Lucas, MIT) |
| 515_trans_zoom_in_circles | Zoom In Circles | transition/gl | deck A splits into a disc and three concentric rings that each zoom in at their own rate, so the picture telescopes toward the middle. (gl-transitions, dycm8009, MIT) |
| 520_trans_split_slide | Split Slide | transition/gl | the frame splits down the middle and its two halves slide past each other in opposite directions. (gl-transitions, OllyOllyOlly, MIT) |
| 521_trans_slide_over | Slide Over | transition/gl | deck B slides in over the frame while deck A shrinks back behind it and darkens, black round the shrinking picture. (gl-transitions, zhmy, MIT) |
| 522_trans_directional_scaled | Directional Scaled | transition/gl | a push that pulls back. (gl-transitions, Thibaut Foussard, MIT) |
| 523_trans_slides | Slides | transition/gl | one deck shrinks toward an anchor on the frame's edge, a corner or its centre and slides away as a shrinking card, uncovering the other. (gl-transitions, Mark Craig, MIT) |
| 524_trans_rolls | Rolls | transition/gl | deck A rolls off the frame, turning a quarter turn about one of its corners like a card pushed round a pin, and deck B is simply behind it. (gl-transitions, Mark Craig, MIT) |
| 525_trans_rotate_scale_vanish | Rotate Scale Vanish | transition/gl | deck A spins one full turn while it shrinks to nothing in the middle of the frame, and deck B fades up over the whole frame as it goes. (gl-transitions, Mark Craig, MIT) |
| 526_trans_rotate_scale_fade | Rotate Scale Fade | transition/gl | the picture spins about the centre while it zooms in and back out, dissolving from deck A to deck B on the way. (gl-transitions, Fernando Kuteken, MIT) |
| 527_trans_rotate_tiles | Rotate Tiles | transition/gl | the picture turns one full turn about the centre while the decks dissolve, and the corners it leaves bare are filled by the picture repeating as tiles, so the frame is never empty. (gl-transitions, haiyoucuv, MIT) |
| 528_trans_fold | Fold | transition/gl | deck B unfolds from the left edge like a concertina opening, squeezing deck A into the shrinking space on the right until it folds away. (gl-transitions, nwoeanhinnogaehr, MIT) |
| 529_trans_simple_flip | Simple Flip | transition/gl | the whole frame flips over like a single card turned about its vertical centre line. (gl-transitions, nwoeanhinnogaehr, MIT) |
| 530_trans_bounce | Bounce | transition/gl | deck A drops out of the frame and bounces on its bottom edge like a blind let go, each bounce lower, until it has fallen away and uncovered deck B. (gl-transitions, Adrian Purser, MIT) |
| 531_trans_squeeze | Squeeze | transition/gl | deck A is squashed flat toward the horizontal centre line, its colours pulling apart vertically as it goes, and deck B shows above and below it until the line is gone. (gl-transitions, gre, MIT) |
| 532_trans_zoom_wipe | Zoom Wipe | transition/gl | deck A punches in and settles back out over the first half of the throw, then a hard edge wipes deck B across it. (gl-transitions, Handk, MIT) |
| 540_trans_simple_zoom | Simple Zoom | transition/gl | deck A zooms into its own centre until it is one magnified point, and deck B fades in over the end of the rush; WAY turns it round, deck B zooming back out of its own centre (the old Simple Zoom Out). (gl-transitions, 0gust1 and Tianshuo, MIT) |
| 542_trans_zoom_in_out | Zoom In Out | transition/gl | deck A zooms into its centre through the first half of the throw, a quick crossfade around the middle swaps the decks, and deck B zooms back out from its own centre to the full frame. (gl-transitions, OllyOllyOlly, MIT) |
| 543_trans_scale_in | Scale In | transition/gl | deck B grows out of its own magnified centre to the full frame while it fades in over deck A. (gl-transitions, haiyoucuv, MIT) |
| 544_trans_dreamy_zoom | Dreamy Zoom | transition/gl | deck A turns and swells into a white-out, and deck B comes back out of the white turning the other way and settling to rest. (gl-transitions, Zeh Fernando, MIT) |
| 545_trans_cross_zoom | Cross Zoom | transition/gl | a zoom blur rushes at a point that slides from the left third of the frame to the right third, and the decks dissolve under it on an exponential ease, so the change happens inside the streak. (gl-transitions, rectalogic, MIT) |
| 546_trans_directional_warp | Directional Warp | transition/gl | a soft front sweeps across the frame. (gl-transitions, pschroen, MIT) |
| 547_trans_swirl | Swirl | transition/gl | the frame winds up into a whirlpool round its centre (tightest in the middle, four turns at the peak) while the decks crossfade, then unwinds onto deck B. (gl-transitions, Sergey Kosarevsky, MIT) |
| 548_trans_water_drop | Water Drop | transition/gl | a drop lands in the middle of deck A and its rings spread outward, rippling the picture inside a disc that grows with the fader, while deck B fades in. (gl-transitions, Paweł Płóciennik, MIT) |
| 549_trans_ripple | Ripple | transition/gl | deck A shivers with rings running out from the centre, harder as the fader travels, and deck B fades in over the ripples. (gl-transitions, gre, MIT) |
| 550_trans_butterfly_wave | Butterfly Wave Scrawler | transition/gl | a butterfly-curve polar function scrawls a wavy displacement over both decks. (gl-transitions, mandubian, MIT) |
| 551_trans_fly_eye | Fly Eye | transition/gl | the frame breaks into a lattice of little lenses. (gl-transitions, gre, MIT) |
| 552_trans_crazy_parametric | Crazy Parametric Fun | transition/gl | deck A is thrown into a storm of concentric interference rings driven by a hypocycloid (a, b), and deck B fades up through the storm as it dies. (gl-transitions, mandubian, MIT) |
| 553_trans_dreamy | Dreamy | transition/gl | a soft crossfade with a sway. (gl-transitions, mikolalysenko, MIT) |
| 554_trans_morph | Morph | transition/gl | each deck is pushed around by the colours of both. (gl-transitions, paniq, MIT) |
| 555_trans_coord_from_in | Coord From In | transition/gl | each deck is read through the other's colours as coordinates. (gl-transitions, haiyoucuv, MIT) |
| 556_trans_revolve | Revolve | transition/gl | the frame is spun round a point just left of centre. (gl-transitions, bread, MIT) |
| 557_trans_tangent_motion_blur | Tangent Motion Blur | transition/gl | deck A swings away round the frame's bottom-right corner like a page thrown off a pile, smeared along its own direction of travel, and deck B swings in round the same corner to land square. (gl-transitions, chenkai, MIT) |
| 558_trans_mosaic_flight | Mosaic | transition/gl | the camera pulls back over an endless floor of tiles, each a copy of one of the decks turned a random quarter turn, flies across it and dives back into one tile, which is deck B the right way up. (gl-transitions, Xaychru, MIT) |
| 560_trans_cube | Cube | transition/gl | the two decks are two faces of a cube that turns a quarter turn to the left. (gl-transitions, gre, MIT) |
| 561_trans_doorway | Doorway | transition/gl | deck A splits down the middle into two doors that slide apart with a touch of perspective, and deck B comes up out of the depth behind them to meet the camera, mirrored in a black floor while it is small. (gl-transitions, gre, MIT) |
| 562_trans_swap | Swap | transition/gl | the two decks trade places as two cards in a room. (gl-transitions, gre, MIT) |
| 563_trans_book_flip | Book Flip | transition/gl | the frame is an open book and deck A is the page on the right. (gl-transitions, hong, MIT) |
| 564_trans_page_curl | Page Curl | transition/gl | deck A peeled off from its lower right corner as a rolling curl with a grey back and a soft shadow. (gl-transitions, Hewlett-Packard, BSD 3 Clause) |
| 565_trans_stereo_viewer | Stereo Viewer | transition/gl | a View-Master lever press: A shrinks to a slide, splits and swings away, B swings in and grows. (gl-transitions, Ted Schundler, BSD 2 Clause) |
| 570_trans_defocus_blur | Defocus Blur | transition/gl | both decks go out of focus together while they cross- fade. (gl-transitions, Sergey Kosarevsky, MIT) |
| 571_trans_hsv_fade | HSV Fade | transition/gl | a crossfade taken in hue, saturation and value instead of red, green and blue. (gl-transitions, nwoeanhinnogaehr, MIT) |
| 572_trans_fade_grayscale | Fade Grayscale | transition/gl | deck A drains to black and white, the grey pictures cross, and deck B blooms back into colour. (gl-transitions, gre, MIT) |
| 573_trans_color_phase | Color Phase | transition/gl | the three colour channels cross over one after another. (gl-transitions, gre, MIT) |
| 574_trans_colour_distance | Colour Distance | transition/gl | pixels where the two decks already look alike switch first, the most different ones last, so deck B grows out of whatever the pictures share. (gl-transitions, P-Seebauer, MIT) |
| 575_trans_edge_fade | Edge Transition | transition/gl | deck A dissolves into a glowing line drawing of its own edges, the drawing crossfades into deck B's, and deck B fills back in from its outlines. (gl-transitions, Woohyun Kim, MIT) |
| 576_trans_pixelize | Pixelize | transition/gl | the picture breaks into ever bigger blocks, crossfades at its coarsest in the middle of the throw, and sharpens back up into deck B; SHAPE makes the cells hexagons (the old Hexagonalize). (gl-transitions, gre and Fernando Kuteken, MIT) |
| 578_trans_kaleidoscope | Kaleidoscope | transition/gl | the crossfading picture is folded seven times over into a spinning kaleidoscope that swells in and out of the middle of the throw. (gl-transitions, nwoeanhinnogaehr, MIT) |
| 579_trans_power_kaleido | Power Kaleido | transition/gl | the frame is thrown into a spinning triangular kaleidoscope, a hall of mirrors that folds the picture ten times over while it turns, and deck B comes out of the mirrors on the far side. (gl-transitions, Boundless, MIT) |
| 580_trans_perlin | Perlin | transition/gl | deck B floods in through the low ground of a soft noise field, blotches of it appearing and spreading until they join, like ink soaking through paper. (gl-transitions, Rich Harris, MIT) |
| 581_trans_burn_noise | Burn Noise | transition/gl | deck A burns away in ragged holes that follow a cloudy fractal noise, each hole rimmed with a glowing orange edge, and deck B shows through the ash. (gl-transitions, liubailin2020@gmail.com, MIT) |
| 582_trans_luma_burn | Luma Burn | transition/gl | deck A burns away from its darkest parts to its brightest, the front running up the picture's own brightness with a red-to-yellow hot edge, and deck B is what is left behind. (gl-transitions, hjm1fb, MIT) |
| 583_trans_luminance_melt | Luminance Melt | transition/gl | based on crosshatch code (from pthrasher), using  simplex noise formula (copied and pasted)", "-> cooler with high contrasted images (isolated dark subject on light background f.e.)", "TODO . (gl-transitions, 0gust1, MIT) |
| 584_trans_crosshatch | Crosshatch | transition/gl | deck B scratches in from the middle of the frame as a mesh of hairline rows and columns. (gl-transitions, pthrasher, MIT) |
| 585_trans_film_burn | Film Burn | transition/gl | the reel catches fire between the two shots. (gl-transitions, Anastasia Dunbar, MIT) |
| 586_trans_fragment | Fragment | transition/gl | deck A shatters into ten Voronoi shards around ten fixed seed points, and each shard flies off in its own direction at its own speed, uncovering deck B underneath. (gl-transitions, lbl, MIT) |
| 590_trans_glitch_displace | Glitch Displace | transition/gl | each deck tears the other apart by its own colours. (gl-transitions, Matt DesLauriers, MIT) |
| 591_trans_glitch_memories | Glitch Memories | transition/gl | a crossfade that stutters. (gl-transitions, Gunnar Roth, MIT) |
| 592_trans_parametric_glitch | Parametric Glitch | transition/gl | deck A is folded through a spiral whose phase comes from deck A's own colour. (gl-transitions, Yoni Maltsman @friendlyspinach, MIT) |
| 593_trans_tv_static | TV Static | transition/gl | the channel changes the old way. (gl-transitions, Brandon Anzaldi, MIT) |
| 594_trans_static_fade | Static Fade | transition/gl | a hard cut hidden in a burst of colour static. (gl-transitions, Ben Lucas, MIT) |
| 595_trans_old_tv_lost_signal | Old TV Lost Signal | transition/gl | a crossfade on a CRT losing hold. (gl-transitions, mernking gitlab: Godswork, MIT) |
| 596_trans_strip_datamosh | Strip Datamosh Glitch | transition/gl | a broadcast signal corrupting through the cut. (gl-transitions, bread, MIT) |
| 597_trans_drop_zone_flicker | Drop Zone Flicker | transition/gl | a 24-step flicker cut. (gl-transitions, bread, MIT) |
| 598_trans_doom_melt | Doom Screen Melt | transition/gl | the 1993 screen wipe. (gl-transitions, Zeh Fernando, MIT) |
| 640_trans_seamless_pan | Seamless Pan | transition | the camera whips sideways off deck A, cuts inside the motion blur and settles on deck B; thirteen speed curves (eases, hits, bounces, swings, rolls, shakes, a handheld pan), any angle, mirror-tiled edges. |
| 641_trans_seamless_zoom | Seamless Zoom | transition | the camera punches into deck A or pulls away from it, cuts inside the zoom blur and settles on deck B; nine speed curves (eases, in-out, hits, swings, handheld shakes), depth and a roll on dials, mirror-tiled edges. |
| 642_trans_seamless_spin | Seamless Spin | transition | the camera rolls off deck A, cuts inside the roll's motion blur and settles level on deck B; half or whole turns about the middle, or half turns about a hinge a frame away at any angle, either way, mirror-tiled edges. |
| 643_trans_seamless_perspective | Seamless Perspective | transition | the camera lunges past deck A toward a point beyond the edge (or backs away), cuts inside the blur and settles on deck B; ease, hit or swing, any direction, mirror-tiled edges. |
| 644_trans_collage | Collage | transition | both pictures cut into rectangles hung in one volume, each lining up from its own viewpoint; the view swings a quarter turn from A's to B's, deck A flying apart into depth and deck B coming together. |
| 645_trans_distortion | Distortion | transition | deck A is pushed off along a grey pattern while deck B is pushed in along it from the other side, so the picture tears along the pattern's shapes as it changes; twelve patterns (triangle mosaic, grain, clouds, stripes, scratches, caustics, sparkle, low-poly facets, zigzag, wavy stripes, shards, halftone), any angle, the pattern sized and turned, mirror-tiled edges; a gradient wipe picked by name (`wipe:`) drives the push in the pattern's place. (hover-effect, Robin Delaporte and Aarni Koskela, MIT) |
| 600_trans_band_sweep | Band Sweep | transition | a colour band crosses behind a straight, arrow or notch edge in eight directions. |
| 601_trans_band_bars | Band Bars | transition | staggered bars shoot down lanes and close into a band: round heads shuffled, or square heads as a staircase. |
| 602_trans_band_stripes | Band Stripes | transition | hairlines appear in travel order and fatten into a bar code that closes into a band. |
| 603_trans_band_iris | Band Iris | transition | a circle, diamond or square grows from the centre, an edge or a corner with a ring of colour. |
| 604_trans_band_cross | Band Cross | transition | a bar, a plus or an X opens out of a line through the centre or an edge. |
| 605_trans_band_rings | Band Rings | transition | round-ended arcs run round concentric rings against each other and close into a disc. |
| 606_trans_band_waves | Band Waves | transition | waving ribbons open one after another and swell into a band. |
| 607_trans_band_swirl | Band Swirl | transition | a lobed shape, a comma or a cog, turns as it grows out of one point. |
| 608_trans_liquid_drip | Liquid Drip | transition | the picture melts off like wet paint: the next picture rises in pointed tongues with tall blobs opening above, then the paint thins into round-tipped drips that let go of drops. |
| 609_trans_liquid_blobs | Liquid Blobs | transition | specks of paint swell into tilted blobs that press together until the cracks between them close. |
| 610_trans_liquid_splash | Liquid Splash | transition | a crown of paint splashes up from the bottom edge, fat round-topped fingers leaning outward with deep gaps between them and the body of the splash climbing after them; trapped pockets close quickly. |
| 611_trans_liquid_streaks | Liquid Streaks | transition | paint flicked in slanted streaks, row by row, closing into one sheet as slashes and dashes. |
| 612_trans_liquid_tide | Liquid Tide | transition | long ragged tongues of paint flood in from a side or the bottom and layer up until the slits close. |
| 613_liquid_gradient | Liquid Gradient | screen | a four-colour gradient folding and drifting like ink in water; footage rides the same warp through the palette. |
| 614_light_leaks | Light Leaks | screen | warm patches of light drift over the picture, white-hot where they meet, flaring on the beat. |
| 615_trans_light_leak | Light Leak | transition | the cut hidden in a burst of warm light that sweeps across and whites out mid-throw. |
| 616_trans_dust_wall | Dust Wall | transition | a cartoon wall of dust rolls in along the floor from the side, its puffs tumbling as they roll and little puffs hopping ahead, and buries the frame. |
| 617_trans_curl_wave | Curl Wave | transition | spiral arms of the next picture open from the edge and wind inward until one curl is left. |
| 618_trans_speed_lines | Speed Lines | transition | zoom streaks fly out of the middle, the burst whites out the frame and the next picture breaks out as a star. |
| 619_trans_ribbon_sweep | Ribbon Sweep | transition | a drawn S ribbon swishes across and splits apart, then rows of pills grow over the frame, then pills of the next picture. |
| 620_gloss_sweep | Gloss Sweep | screen | a band of light glides over the picture, lighting its bright parts and bevelled edges, with a rainbow rim. |
| 621_edge_runner | Edge Runner | screen | the picture's outlines glow like neon and two bright comets run round them. |
| 622_trans_cloud_bank | Cloud Bank | transition | curling cartoon cloud rolls in from any side and closes over the frame, the last of it going as hooks and specks. |
| 623_trans_fire_wall | Fire Wall | transition | a rolling flood of cartoon fire in flat orange and yellow fills the frame, then breaks into pointed flames that drift up and away on the wind; the last of it is two separate flame licks that drift on, shrink and go out. |
| 624_trans_electric_wipe | Electric Wipe | transition | a hand-drawn lightning bolt sweeps across at any angle as the edge between the pictures, redrawn on every drawing. |
| 625_trans_smoke_burst | Smoke Burst | transition | cartoon smoke puffs, toon-lit spheres, burst out of a point and fill the frame; a ragged hole tears open to the next picture. |
| 626_trans_liquid_tiles | Liquid Tiles | transition | cel-drawn liquid opens the next picture in tiles. |
| 627_trans_liquid_bloom | Liquid Bloom | transition | cel-drawn liquid blooms out over the frame and opens on the next picture inside it. |
| 628_trans_liquid_swirl | Liquid Swirl | transition | cel-drawn liquid winds or sweeps in and opens on the next picture. |
| 629_trans_liquid_strokes | Liquid Strokes | transition | cel-drawn liquid brushed across the frame in fat strokes. |
| 630_trans_paint_pour | Paint Pour | transition | deck B pours down over deck A like thick paint. |
| 631_trans_paint_bands | Paint Bands | transition | paint drawn in parallel strokes that grow in place. |
| 632_trans_paint_splatter | Paint Splatter | transition | paint is flung across the frame. |
| 633_trans_liquid_splat | Liquid Splat | transition | deck B comes in as water: a jet that opens into a leaning bell and rolls over a dark pocket, a wave rolling in from a corner, a splat, a flowing front, a curling wave or a splash whose column bends round into a broad C. |
| 634_trans_spiral_splash | Spiral Splash | transition | the next picture swirls or splashes in over the frame. |
| 635_trans_slash_burst | Slash Burst | transition | white claw swipes of three curved blades rip the frame open one after another, and the next picture floods in between them. |
| 636_trans_ray_burst | Ray Burst | transition | the next picture bursts out of the middle along rays. |
| 637_trans_liquid_flood | Liquid Flood | transition | a flood of cartoon liquid surges in from a bottom corner and fills the frame. |
| 638_trans_smoke_cover | Smoke Cover | transition | cartoon smoke or fire covers the frame and clears away to the next picture. |
| 639_trans_scribble_fill | Scribble Fill | transition | the old picture is crossed out with a marker and the next one shows through. |
| 660_trans_puff_burst | Puff Burst | transition | a cartoon cloud puffs up out of the middle, round puffs coming in one by one with grey arcs of inner bumps, and swells over the frame; the next picture then bursts open in the middle of the white as a ragged hole bitten by the cloud's bumps, three small holes open round it and are swallowed, and the cloud is pushed out past the edges, leaving a few little puffs in the picture that shrink away. |
| 661_trans_drip_sweep | Drip Sweep | transition | a sheet of white cartoon liquid sweeps over the frame with a fringe of round-tipped fingers leaning on ahead of it; then broad tongues of the next picture follow, the white strands between them pinch into beads along their lines, and the beads hop apart a little and shrink away behind the front. |
| 663_trans_bolt_burst | Bolt Burst | transition | blue cartoon lightning crackles across the old picture, a new jagged bolt every frame, thicker and thinner along its length; a spiky blue star bursts out of the middle among them and swells over the frame, the frame flashes white and the white cracks open along black zigzags; then the next picture is there behind a blue explosion: a spiky star in the middle with long wedge rays out to the edges, which thin to needles and shrink back into the middle until it is gone. |
| 664_trans_sparkle_swipe | Sparkle Swipe | transition | a splash of white bursts out on the old picture and swells into a huge tilted drop, throwing off a curl of white, and floods the frame; the next picture closes in from both sides like a wiper, leaving a band of white that swings over to lie corner to corner, thin slivers of white beside it; the band pinches thin in the middle with a hook curling off its foot, breaks into a dotted line of pointed dashes and is gone. |
| 665_trans_blast_flicker | Blast Flicker | transition | a small pink cartoon blast puffs up from the floor, a lumpy cloud with a white-hot core, dark hollows and flame tips that curl, swells and bursts; tongues of pink flame over white flood the frame, it flashes white with dark branching streaks, and the frame is pink, flickering with white cracks; then the next picture burns through it in round lumpy holes that open all over, swell and join, until only points of pink are left between them, which shrink to specks. |
| 670_trans_dust_cloud | Dust Cloud | transition | a cartoon cloud of dust bursts up from the floor and rushes at the viewer until its puffs fill the frame. |
| 671_trans_popcorn_puffs | Popcorn Puffs | transition | bright cartoon puffs with scalloped edges swallow the frame. |
| 672_trans_frost_burst | Frost Burst | transition | a cartoon burst of icy colour blows open above the middle and fills the frame. |
| 674_trans_scallop_close | Scallop Close | transition | the next picture closes in over the old one from every edge, as a cartoon iris with a bright rim. |
| 675_trans_ember_bubbles | Ember Bubbles | transition | white and pale grey cartoon bubbles crowd in from the edges and close over the frame. |
| 676_trans_candy_clouds | Candy Clouds | transition | soft cartoon cloud lumps puff up over the frame, each a flat white face on a thick grey underside, wrapped in a soft haze. |
| 681_trans_liquid_cover | Liquid Cover | transition | a breaking wave of cartoon liquid covers the whole frame, hides the cut, and drains away to the next picture. |
| 682_trans_paint_cover | Paint Cover | transition | dry brush strokes paint over the whole frame, hide the cut, and dark strokes sweep the paint away to the next picture. |
| 685_trans_iris_cover | Iris Cover | transition | grey smoke swirls in round the old picture and twists it shut, then the next picture bursts open in a flower. |
| 686_trans_swoosh_cover | Swoosh Cover | transition | grey smoke swells over the frame, then swooshes sweep it away to the next picture. |
| 687_trans_puff_burst | Puff Burst | transition | a bunch of golden cartoon puffs, long petals round the outside and rounder puffs inside, pops up a little left of the middle, swells and rushes at the viewer; the puffs flatten and part as they fly out past the edges and leave a pale golden sheet; then a dark splat opens a little off the middle, its thin drop-shaped petals and needle spikes fattening into broad lobes that swallow the sheet and show the next picture. |
| 688_trans_smoke_shear | Smoke Shear | transition | grey cartoon smoke rolls in from the top right, the left and the bottom right in lumpy merged puffs lit pale on top, and closes over the frame; then the wind takes it: the puffs stretch into streaks with pointed tails, a tear runs across from the left, and the streaks thin to slivers and wisps that fly off, leaving the next picture. |
| 689_trans_water_flood | Water Flood | transition | the next picture comes in as water from two sides at once: clusters of thin fingers with round tips rise at the bottom left and reach in from the right edge, bending over as they grow, then two fat streams rear up, one hooking over from the bottom left and one pouring in from the right and hooking back, and swell over the frame; where the waters meet a curved dark seam is left that pinches into long rounded drops strung along it, and each drop shrinks away where it is, the biggest last. |
| 693_trans_speed_streaks | Speed Streaks | transition | white streaks of light with a pink rim race in from the left and swallow the frame, then break up and shoot off to the right. |
| 697_trans_meteor_cloud | Meteor Cloud | transition | a red splash flicks open near the top left and a red beam with tan streaks shoots from it down to the lower right, leaving a wavy dripping strand; a lopsided pile of lumpy tan billows, each with a red crescent low on its right, boils up from the strike and fills the frame; then the next picture breaks through it in dark crooked tongues that eat the cloud from the lower right until only a few rimmed slivers are left, and they go too. |
| 698_trans_whip_paint | Whip Paint | transition | a dry brush whips the next picture onto the frame: a thin flick of paint grows into a curved stroke with a fat ragged head, sweeps round and down the left side as a broad bow split by a slit and runs along the bottom; fat brush strokes shoot up and to the right one after another, and the paint closes in from the upper right, the last round-ended fingers of the old picture shrinking back into the lower left corner; grey rims and thin grey streaks in the paint. |
| 699_trans_shard_flash | Shard Flash | transition | a lopsided ring of light charges in the middle, cracks into hooked shards round a lumpy ball, and the frame flashes full of white beams on blue; the next picture shows between the beams as they narrow into needles and run out past the edges, and a loose clump of white flecks hangs in the middle, drifts apart and is gone. |
| 700_trans_blast_billows | Blast Billows | transition | a few pointed white flecks flash up on a grey core, then a lopsided pile of white billows on a grey body bursts out from that spot, each billow with a grey crescent low on its right; the pile swells past the edges and rushes at the viewer, the grey between the billows thins to tapering cracks that close, and the billows are windows on the next picture. |
| 701_trans_stream_flood | Stream Flood | transition | a thin stream of blue cartoon water shoots up from the bottom edge, snakes across the frame with a round head and slaps the far side; the water floods back over the frame from where it struck, its front torn into slanted slivers that pinch into drops, drift down and shrink, while the stream whips about and drains into the flood, leaving the next picture. |
| 702_trans_blast_ring | Blast Ring | transition | a thin spiky streak flares up a little above the middle and bursts into a wide cream blast cloud of mixed billows, each with a red crescent low on its right; the cloud swells over the frame, then a hole punches open right of the middle inside a ragged red ring streaked with darker red, rushes out past the edges, and the ring breaks into shards that fly off, showing the next picture. |
| 703_trans_flash_rip | Flash Rip | transition | the frame flashes pale yellow, then the flash rips like fabric along a slant in two clusters that grow toward each other, with a few loose tears between; each tear opens as a long lens torn at its ends and lips into thin splinters that trail out to needle points, a flat deep red glowing softly into the next picture in its dark middle; the tears join until the flash is left as long pale slivers that thin to sparks and go. |

The 5xx transitions are ports of gl-transitions
(https://github.com/gl-transitions/gl-transitions), each from a file the
repo marks MIT (564 and 565: BSD 3 and 2 Clause); every document names its
original file, author and notice and carries its licence text in its header. They are grouped by ten:
501-515 shape wipes and irises, 520-532 slides and moves, 540-558 zooms and
warps, 560-565 faces in 3D, 570-579 colour, blur and pixel fades, 580-586
burns and melts, 590-598 glitch and static (seed.rs `TRANSITION_PRESETS`
lists them in that order, after the house transitions).
