# The effects library

Built-in Splash modules for Motion documents: `use mod.motion.*` (the document's vocabulary), then `use mod.motion.modules.<module>.*`.
  A file globs one vocabulary: the other (`mod.post`, `mod.scene`, `mod.kernel`) is used by name, `post.Glow{…}`.
- Each effect's header in its file says what it looks like, lists its parameters with their ranges, and
  gives an example to copy.
- "Shown in" names the plates of Makepad's P(DOOM) reference film that use the effect (the film itself
  is not part of this repository).
- With `use mod.motion.*`: `prog`, `remap`, `pulse`, `ease(@name, u)` (any ease a key takes, by
  its name: `ease(@ease_out_expo, u)`, one native call), `hashn`, `vnoise`, `memo`, the math builtins
  (double precision on numbers), and list methods `map filter find any all sum`.
- Rate shapers reshape any ease: `@there_and_back`, `@there_and_back_with_pause`, `@running_start`,
  `@wiggle`, `@squish`, `@not_quite_there`, `@lingering`, `@exponential_decay`, `@double_smooth` (over
  linear, default parameters); over another ease or with parameters use the call form
  `wiggle(@ease_out, 3)`, `squish(@ease_in_out, 0.2, 0.9)`.
- `live()`: the host's ambient seconds (default document `t`); in DECK, seconds since slide entry, running through story holds and loops. Read it in draw/property functions or kernel parameter functions.
- `lang()`: the language this render is for (`"en"`: as written; DECK's output window gives the language chosen there, e.g. `"zh"`). A document writes each text it shows in the languages it is shown in and picks by it (`if lang() == "zh" { … }`).
- The `accents` module shows on its own plate, `engine/motion/showcase/accents/accents.splash`.
- The `cel` module shows on its own plate, `engine/motion/showcase/cel/cel.splash`.
- Your own modules work the same way, through `import(asset(id, rev))` (stage-motion SKILL.md, §2).

| effect | looks like | module | shown in |
|---|---|---|---|
| `accent_burst` | rays shot out of a point: straight, swirled or wavy, a full circle or a fan | `accents` | showcase/accents |
| `accent_confetti` | small dots, rings, squares, triangles and crosses thrown out, turning and shrinking away | `accents` | showcase/accents |
| `accent_ring` | a ring, polygon or star that bursts open while its line thins; filled, it pops and fades | `accents` | showcase/accents |
| `accent_arc` | a short arc chasing round a circle or a tilted ellipse, with thinner echoes behind it | `accents` | showcase/accents |
| `accent_swoosh` | a stroke running along a curve or a list of points, with an arrow head (a pointer that can stay) | `accents` | showcase/accents |
| `accent_lines` | speed lines: parallel strokes of unequal length streaking across a box | `accents` | showcase/accents |
| `accent_target` | a lock-on: a dot pops, a ring opens, ticks shoot out along the axes, a circle of dots follows | `accents` | showcase/accents |
| `accent_spinner` / `accent_orbit` / `accent_chevrons` / `accent_wave` | loaders that loop on seconds: marks round a circle with a running spot, turning arcs, marching chevrons, a travelling wave | `accents` | showcase/accents |
| `cel_fire_swirl` | a cel fire swirl: a flame comet runs round and swells into a ball of fire with red curls in its yellow core | `cel` | showcase/cel |
| `cel_fireball` | a burning ball: a crescent glows up into a drop, the drop into a tall yellow ball under a red crown curling over to one side | `cel` | showcase/cel |
| `cel_fire_streak` | a fire streak: a flame shoots in from the left along the ground | `cel` | showcase/cel |
| `cel_fire_burst` | a small fire burst: a spark swells into a lobed puff of flame, a tall lobe in the middle and smaller ones either side, hot yellow inside | `cel` | showcase/cel |
| `cel_flame_wisps` | swirling flame wisps: a flame rolls in low from the left with tongues along its back, rears up on the right into a tall wide flame | `cel` | showcase/cel |
| `cel_bolt` | a vertical lightning bolt: a wiggly stroke with a white core, a thin cyan rim and a blue glow, redrawn every frame so it jumps rather than flows | `cel` | showcase/cel |
| `cel_crackle` | a burst of electric crackle: a thin lightning glyph strikes down, the charge spreads into a wide hooked arc, a jagged column and a low jagged run | `cel` | showcase/cel |
| `cel_electric_ring` | a jagged ring of electricity: a thin lobed loop that bursts out from a point with short cracks inside, settles into a rounder ring | `cel` | showcase/cel |
| `cel_electric_burst` | a radial burst of glowing spikes: a ring of thin needle-shaped rays (pointed at both ends, white core, cyan rim) shoots out from a point | `cel` | showcase/cel |
| `cel_energy_slash` | a glowing energy slash: a flat white blade between two level edges, its front a slanted cut that bulges forward | `cel` | showcase/cel |
| `cel_twinkle` | a twinkle: a four-point sparkle star with a ring flash | `cel` | showcase/cel |
| `cel_zap` | hand-drawn electric strokes that jump, redrawn every drawing: a zigzag spark, a bending strike with a curved bolt, or a burst of jagged shards | `cel` | showcase/cel |
| `cel_beam` | glowing electric strands, redrawn on every drawing so they jump rather than flow: jagged polylines, tapered and gapped into pieces and specks | `cel` | showcase/cel |
| `cel_arc_loop` | electric loops: jagged strokes drawn round a centre (straight runs between knees, fine angular jag, uneven lobes) | `cel` | showcase/cel |
| `cel_flash_ring` | rings of light: rings that swell out from a point, drawn as pointed crescents and thin arcs that break into dashes and specks | `cel` | showcase/cel |
| `cel_spark_star` | stars and sparks of light: pointed stars and needle sparks, pointed at both ends, flat with a hot core and a soft glow | `cel` | showcase/cel |
| `cel_smoke_puff` | a cartoon smoke puff: it rises from a point on the ground leaning left and swells into a big round head on a thick neck | `cel` | showcase/cel |
| `cel_cloud_puff` | a cartoon smoke cloud bursting up off the ground: a mound of round puffs swells into a wide arch while a cave opens under it from the ground | `cel` | showcase/cel |
| `cel_mushroom` | a cartoon mushroom cloud: a lumpy stem shoots up from a small puff and a cap of round lumps swells out on top of it, wider than tall | `cel` | showcase/cel |
| `cel_puff_ring` | a cartoon puff burst: a four-point sparkle flashes out | `cel` | showcase/cel |
| `cel_bubbles` | a burst of foam balls: one ball pops up, then a tight cluster of round white balls bursts out of it, piled over each other (the lower ones in front) | `cel` | showcase/cel |
| `cel_dust_trail` | a cartoon dash puff, seen from the side: the cloud a runner leaves as they zoom off | `cel` | showcase/cel |
| `cel_puff_hollow` | a cartoon puff of round lumps that grows and is then hollowed into its rim | `cel` | showcase/cel |
| `cel_puff_rim` | a cartoon puff eaten from the inside until only its rim is left | `cel` | showcase/cel |
| `cel_toon_puffs` | a cluster of round smoke puffs drawn as spheres under a two-tone toon light: each puff is white where it faces the light and grey on its far side | `cel` | showcase/cel |
| `cel_burst_puff` | a cartoon smoke burst: a puff bursts open round a dark star and comes apart into crescents and slivers on its rims, which thin and go | `cel` | showcase/cel |
| `cel_drift_cloud` | cartoon smoke clouds that grow, drift and come apart | `cel` | showcase/cel |
| `cel_cloud_bank` | a cartoon cloud bank: a small puff on the ground swells into a cumulus of round lobes that grows to the right into a long lumpy bank | `cel` | showcase/cel |
| `cel_dust_roll` | cartoon dust kicked up along the ground: a train of puffs running right, or a spray of chips that lands as rubble | `cel` | showcase/cel |
| `cel_dust_wave` | a cartoon dust wave, white with one grey toon shade along its lower left: a puff rolls in from the right and grows into a low wedge | `cel` | showcase/cel |
| `cel_dust_tear` | cartoon dust dragged along the ground by the wind, cream in two flat tones | `cel` | showcase/cel |
| `cel_explosion` | a cartoon explosion, drawn in flat white (any `color`) | `cel` | showcase/cel |
| `cel_impact` | a cartoon impact seen side on: along a flat impact line a spray of teardrop sparks bursts up and down | `cel` | showcase/cel |
| `cel_flash_burst` | cartoon flash bursts in clean strokes, redrawn every frame: a sun whose ring parts into arcs, or a spiky star that flashes and curls away | `cel` | showcase/cel |
| `cel_flash_bits` | cartoon flash bits: small flat pieces thrown out of one point | `cel` | showcase/cel |
| `cel_flash_spurt` | a liquid spurt springing up from a point: a drop at the foot shoots a jet of four dashes, then a wide arch and a ball that breaks into crescents | `cel` | showcase/cel |
| `cel_flash_curl` | a cartoon smoke curl: a keyed ribbon rising from a cut bends into a leaning S-curl and a question mark | `cel` | showcase/cel |
| `cel_swish` | a swish: one crescent stroke, pointed at both ends, swoops clockwise round a flat loop: up the left, over the top | `cel` | showcase/cel |
| `cel_swish_triple` | a triple swish: a thin crescent rises on the left, two more join it side by side, and the bundle of three sweeps over and down across the middle | `cel` | showcase/cel |
| `cel_scribble_spiral` | a hand-drawn spiral scribble: a pen stroke of even width draws on from the upper right, runs round a big loop and winds into the middle | `cel` | showcase/cel |
| `cel_scribble_loops` | a pen scribble of loops: a short upright pen line grows taller and goes wavy, then the pen sweeps back and forth across it ever wider | `cel` | showcase/cel |
| `cel_splash_burst` | a tossed splash of water, drawn on twos and threes | `cel` | showcase/cel |
| `cel_splash_crown` | a goo wipe, drawn on threes: thick liquid smears in from the left in three bands joined at their left end like a letter E | `cel` | showcase/cel |
| `cel_shape_pop` | a cartoon liquid swoop: a splat with fingers appears at the upper left | `cel` | showcase/cel |
| `cel_pen_scribble` | a felt-pen scribble: one even pen line with round ends is drawn on along its path | `cel` | showcase/cel |
| `cel_swish_flight` | swish strokes in flight: white strokes pointed at both ends, each sliding along its own gentle arc (or an arc that curls at its end) | `cel` | showcase/cel |
| `cel_swish_burst` | a burst of swish strokes: strokes pointed at both ends, each on its own path of two or three arcs (straight runs, swings and curls) | `cel` | showcase/cel |
| `cel_swish_loop` | a looping swish: a bundle of four fine strands, side by side, runs along one long winding path, drawing on at the front and wiping off at the back | `cel` | showcase/cel |
| `cel_swish_sickle` | a sickle swish: a fat white crescent with licks on its inner edge and a soft grey shade outside; it sweeps round, thins and parts into specks | `cel` | showcase/cel |
| `cel_swish_liquid` | a water swish, redrawn on every drawing: a white splash with a soft dark-grey shade on its lower right edges | `cel` | showcase/cel |
| `cel_swish_wisps` | a wisp knot: a small knot of soft white wisps climbs a snake from the bottom middle; short crescents part | `cel` | showcase/cel |
| `cel_shape_rays` | white streaks: a zoom burst of streaks speeding out | `cel` | showcase/cel |
| `cel_shape_whip` | a whip: a pointed white blade runs round a tilted loop: a question-mark hook straightens, slides to the lower left, curls into a J and flies back | `cel` | showcase/cel |
| `cel_shape_trail` | a trail: a deep wavy white stroke draws on and dries into drops from its tail (45 frames, 24 drawings a second) | `cel` | showcase/cel |
| `cel_shape_ring` | a rolling ring: a thin white crescent rolls smoothly round three slanted loops, each breaking into drops (59 frames, 24 drawings a second) | `cel` | showcase/cel |
| `cel_line_hop` | a hand-drawn white line drawn twelve times a second | `cel` | showcase/cel |
| `cel_line_burst` | white line strokes that burst apart and break up: thin smooth round-ended strokes drawn anew twelve times a second, flying out | `cel` | showcase/cel |
| `cel_pill_burst` | a flying white drop that pops: a drop (round head, pointed tail) travels pointing along its path, rounds into a ball or a two-lobed blob | `cel` | showcase/cel |
| `cel_blob_trail` | a white blob or dash with a trail: it flies along a curve dropping dots and breaks or splashes into dashes, blobs and dots that shrink to specks | `cel` | showcase/cel |
| `cel_brush_curl` | a brush-like flat white shape: a thin line that fans out into speed lines | `cel` | showcase/cel |
| `cel_speed_shard` | flat white speed shapes, a new drawing twelve times a second | `cel` | showcase/cel |
| `cel_brush_dry` | a dry brush stroke that runs along its own track like a train, redrawn twelve times a second | `cel` | showcase/cel |
| `cel_act_drop` | a cartoon drop of water, flat white with a coloured glow, drawn on ones: a bead swells out of a thin neck at the top, the neck snaps | `cel` | showcase/cel |
| `cel_act_shard` | shards of light: flat angular strokes with a lighter inner facet and a soft glow | `cel` | showcase/cel |
| `cel_act_burst` | a cartoon fire star, flat cel tones with a warm glow, drawn on twos | `cel` | showcase/cel |
| `cel_act_streak` | streaks of light: thin flat strokes with a tight coloured glow | `cel` | showcase/cel |
| `cel_act_flood` | a cartoon liquid flood that covers the whole box, flat cel colour (white by default; any `color`): three sloshes fill the box in turn | `cel` | showcase/cel |
| `cel_actc_streak_rain` | streak rain: glowing white pills (long capsules, one end a little fuller) fly up and to the right on parallel lanes, a new place every drawing | `cel` | showcase/cel |
| `cel_actc_water_drop` | cartoon water, flat cel liquid: a drop falls, puffs into a dome, bursts into a crown, lies down as ripples round a jet | `cel` | showcase/cel |
| `cel_dyn_liquid` | a glossy liquid stroke: a short fat orange dash with a round head and a pointed tail drops in from the upper right | `cel` | showcase/cel |
| `cel_dyn_orb` | glowing energy orbs: flat white shapes with a soft blue glow, drawn on twos | `cel` | showcase/cel |
| `cel_dyn_ring` | energy rings: flat white shapes with a soft blue glow and a light cyan tone, drawn on twos | `cel` | showcase/cel |
| `cel_dyn_slash` | spikes, a flat cel shape keyed per drawing | `cel` | showcase/cel |
| `cel_dyn_puff` | a dark smoke pop in flat cel shapes: a four-point twinkle pops into a small lumpy puff that swells into a cauliflower ball | `cel` | showcase/cel |
| `cel_dync_sweep` | streak fills: the frame fills with long horizontal or slanted streaks | `cel` | showcase/cel |
| `cel_dync_liquid` | a cartoon water surface that fills the frame: long rippling bands of blue in four flat tones | `cel` | showcase/cel |
| `cel_dync_orb` | orbs: liquid light that gathers into a ball and comes apart | `cel` | showcase/cel |
| `cel_dync_burst` | bursts: energy that gathers at a point and bursts out | `cel` | showcase/cel |
| `cel_dync_swirl` | a swirl of glowing liquid light: pale bodies with a deep rim on the lower right and white glints, laid back to front | `cel` | showcase/cel |
| `cel_dync_blast` | cartoon blasts | `cel` | showcase/cel |
| `cel_dync_stroke` | a liquid stroke (92 drawings), plain white with no trail: it whips out, runs left, is flung up and over into a hook | `cel` | showcase/cel |
| `cel_dync_brush` | blade strokes along curved paths, trimmed on and off (39 drawings): two first marks flick in off centre; thin violet blades with white cores | `cel` | showcase/cel |
| `cel_dync_fire` | a cartoon fireball: a small flame and smoke curl; bolts strike up by a yellow column; a lobed fireball with smoke | `cel` | showcase/cel |
| `cel_dyn_crescent` | a crescent swish, one flat tone with a soft glow: a blade of light flicks up from the lower left | `cel` | showcase/cel |
| `cel_act_spikes` | a spike burst, white needles in a strong coloured glow: clusters of jagged energy needles shoot up from the ground | `cel` | showcase/cel |
| `cel_act_crown` | an arch crown, white in a wide coloured glow | `cel` | showcase/cel |
| `cel_act_drip` | a falling drop: a drop swells at the top, falls and stretches into a long teardrop trailing beads | `cel` | showcase/cel |
| `cel_act_cloud` | a dust cloud, grey with lit tops and a gloss on the big puffs: a small cluster of puffs pops up and bursts into a wide cloud | `cel` | showcase/cel |
| `cel_act_bolt` | forked lightning, a cyan body with a white core in a cyan glow: a bolt grows down from the top into a wide branching tree | `cel` | showcase/cel |
| `cel_act_blast` | a blast puff, grey with lit tops: a jet of smoke shoots out to the right and balloons at its head | `cel` | showcase/cel |
| `cel_act_poof` | a dust poof in one flat dark tone: a sprout on the ground swells into a lumpy puff that throws up horns | `cel` | showcase/cel |
| `cel_act_puffpop` | a popping puff heap: a lump swells on the ground into a wide heap of round puffs that leans to one side | `cel` | showcase/cel |
| `cel_act_wisps` | energy wisps, white in a cyan glow: a small knot of three fat commas pops in the middle | `cel` | showcase/cel |
| `cel_act_sheaf` | a light sheaf, white in a cyan glow: a small flash pops low on the right, a sheaf of broad light blades fans out from it up and to the left | `cel` | showcase/cel |
| `cel_act_plop` | a water plop in three flat tones: a dark spot opens on the surface, a pale dome swells up out of it | `cel` | showcase/cel |
| `cel_act_spray` | a water spray, white with cyan insides in a cyan glow: a drop rings the surface, a jet shoots up out of a little puddle and snaps off a bead | `cel` | showcase/cel |
| `cel_act_sprite` | a light sprite, white in a cyan glow: a small glowing comet pops in on the left, swells as it streaks along the bottom, climbs the right side | `cel` | showcase/cel |
| `cel_act_mushroom` | a mushroom blast in white and greys: a low lumpy mound swells on the ground, rises into a column | `cel` | showcase/cel |
| `cel_act_sparks` | a spark streak, white in a wide pale glow: a small torn shard of light flicks on low on the left | `cel` | showcase/cel |
| `cel_act_lance` | an energy lance, white in a coloured glow: a spark at the upper right | `cel` | showcase/cel |
| `cel_dyn_zigzag` | an electric zigzag, white in a cyan glow: specks twinkle and drift, a short zigzag flickers at the top and goes out | `cel` | showcase/cel |
| `cel_dyn_swish` | a light swish, white in a peach glow: a sliver flicks in and lashes down to the left into a swish whose head curls up and shrinks away | `cel` | showcase/cel |
| `cel_dyn_swirl` | a water swirl: a drop pulls into a curling stream that hooks over and sweeps its foot out | `cel` | showcase/cel |
| `cel_dyn_comet` | a light comet, white in a gold glow: a dot lights and stretches into a little comet that hooks, darts up to the right and knots | `cel` | showcase/cel |
| `cel_dyn_puffcurl` | a tearing puff, white lit tops over a grey shade in a grey glow: a sparkle flicks and grows a long spike, a round puff of merged lobes bursts out | `cel` | showcase/cel |
| `cel_dyn_vortex` | a light vortex, white in a blue glow: curved barbed blades of light sweep in from the lower left and the right, gather into a fan hanging from a hub | `cel` | showcase/cel |
| `cel_dyn_gust` | an energy gust, white in a cyan glow: small sharp flicks lick up off the ground on the left, a puff of light swells there | `cel` | showcase/cel |
| `cel_actc_claw_burst` | a cartoon claw burst: a star of orange flame petals with a pale rim bursts open round a hollow and splits into a ring of hooked claws that fly out at | `cel` | showcase/cel |
| `cel_act_puff` | a cartoon blob of liquid light eaten from below until only its rim is left: a drip on its stem swells into a three-lobed blob | `cel` | showcase/cel |
| `cel_ffx_rays` | speed rays: a zoom burst | `cel` | showcase/cel |
| `cel_ffx_spark` | spark bursts | `cel` | showcase/cel |
| `cel_ffx_bolt` | lightning: white bolts with a cyan glow, redrawn on twos | `cel` | showcase/cel |
| `cel_ffx_swoosh` | swooshes of light: brush strokes of white light with a faint cyan edge | `cel` | showcase/cel |
| `cel_ffx_fire` | fire blasts in flat cel tones | `cel` | showcase/cel |
| `cel_ffx_crackle` | crackling electric outlines: white lines with a cyan glow, re-jagged on every drawing | `cel` | showcase/cel |
| `cel_ffx_puff` | a dust puff in one flat tone: a sprout at the ground flicks into a splash of four prongs and swells into a wide cloud of round humps | `cel` | showcase/cel |
| `cel_ffx_spill2` | a slosh of flat cartoon liquid in one tone, drawn on twos: a sliver curls into a hook | `cel` | showcase/cel |
| `cel_ffx_spill3` | flat cartoon liquid in one tone, drawn on twos | `cel` | showcase/cel |
| `cel_ffx_swipe` | a dry-brush swipe: a flat stroke of energy, a brush of seven strands, sweeps up across the frame from the lower left to the upper right | `cel` | showcase/cel |
| `cel_ffx_comet` | a comet stroke of light: a spark swells into a stroke with a white head and a blue tail that runs a lasso | `cel` | showcase/cel |
| `cel_ffx_cswoosh` | a double brush ring: a brush stroke of white light in a cyan glow runs round a circle and, as it dries into bristle fingers and wipes itself away | `cel` | showcase/cel |
| `cel_ovl_liquid` | water: glossy liquid, a flat body tone with pale glints | `cel` | showcase/cel |
| `cel_ovl_flare` | flares of light, white torn shapes in a glow, each drawing new | `cel` | showcase/cel |
| `cel_ovl_spark` | sparks: white-hot pieces in a soft glow, flung from one point | `cel` | showcase/cel |
| `cel_ovl_slash` | slashes of light: white torn blades and streaks in a cyan glow, each drawing new | `cel` | showcase/cel |
| `cel_ovl_crack` | a crack of light: a white crack in a soft blue bloom | `cel` | showcase/cel |
| `cel_ovl_smoke` | dark smoke: flat cartoon smoke in two tones, a light face and a darker shade on the side away from the light | `cel` | showcase/cel |
| `cel_ovl_plume` | a dark smoke plume: flat cartoon smoke in two tones, a light face and a thin darker shade on its right | `cel` | showcase/cel |
| `cel_ovl_jet` | a dark smoke jet: flat cartoon smoke streams out of a thin point at the lower left and fans out up and to the right into a heap of round puffs | `cel` | showcase/cel |
| `cel_ovl_mushroom` | a small dark mushroom of smoke: flat cartoon smoke, a dark body with light gloss crescents on its upper lumps | `cel` | showcase/cel |
| `cel_ovl_combo` | combined slashes of light: thin white slashes in a tight blue glow | `cel` | showcase/cel |
| `cel_ovl_combo3` | combined puffs: glowing embers bursting, without smoke | `cel` | showcase/cel |
| `cel_ovl_combo4` | combined puffs: one layer of white puffs with a grey shade | `cel` | showcase/cel |
| `cel_ovl_combo5` | combined cuts: long thin crescent cuts of light sweep across the frame one after another, the head running ahead along the arc and the tail following | `cel` | showcase/cel |
| `cel_fire2_ball` | a falling fireball in two flat tones under a soft red glow: a fireball shaped like a flame, with a lit orange edge, drops in from the top | `cel` | showcase/cel |
| `cel_fire2_streak` | a sideways fire streak, a seamless loop: one flame band streaming from a round head and tapering to a point | `cel` | showcase/cel |
| `cel_fire2_flare` | a flame flare-up: a small flame catches low in the middle and shoots up into a tall leaning column | `cel` | showcase/cel |
| `cel_fire2_spirit` | a rising flame swirl: a small flame catches at the bottom, curls up into a hooked C, swells into a tall S-shaped flame that twists as it rises | `cel` | showcase/cel |
| `cel_fire2_sideblast` | a sideways fire blast: red darts flick out to the right and swell into a lobed flame mass with cusped edges and pale hot shapes inside | `cel` | showcase/cel |
| `cel_fire2_curl` | a curling fire burst: a spark pops into a small core, four fat flame tongues sweep out sideways and hook round into spirals | `cel` | showcase/cel |
| `cel_fire2_groundblast` | a ground fire blast: a pale spark ticks in the air and drops, splashes on the ground as a fan of spiky flame tongues round a pale star | `cel` | showcase/cel |
| `cel_fire2_pillar` | a fire pillar from the sky: a white twinkle flares on the ground, a white beam drops onto it and thins to a hair | `cel` | showcase/cel |
| `cel_ffx_crawl` | an electric crawl: a small jagged knot flickers and spins, then unrolls into a long jagged S-wave | `cel` | showcase/cel |
| `cel_ffx_crack` | an electric crack explosion: a white star flashes and bursts into a knot of spark needles that throws five long jagged cracks past the frame's edges | `cel` | showcase/cel |
| `cel_ffx_heartpop` | a heart pop in red paint: a small heart appears, swells and holds, then pops into a ring of soft blobs that spread out, stretch into upright drops | `cel` | showcase/cel |
| `cel_ffx_bloom` | a spark bloom: sparks spiral in to a point and orbit a hot core that charges with a turning cross of glints and implodes | `cel` | showcase/cel |
| `cel_ffx_claw` | a claw swipe in red paint: a few jagged scratches flick in | `cel` | showcase/cel |
| `cel_ovl_billow` | a smoke billow: dark smoke puffs well up out of the bottom edge one after another and pile into a plume that leans to one side as it rises | `cel` | showcase/cel |
| `cel_act_splash` | a water splash: a small cup jumps up and opens into one broad ragged sheet leaning right | `cel` | showcase/cel |
| `cel_dyn_smokepuff` | a smoke puff: a small lumpy puff pops up with a plume curling off its top, bursts into one big merged mass of billows | `cel` | showcase/cel |
| `cel_fire3_ringblast` | a fire blast from a spark: a dot, a streak shooting up, a ball that flashes pale inside a tilted ring with speed lines | `cel` | showcase/cel |
| `cel_fire3_firedash` | a flame flies to the right: a red dart swells into a rolling mass whose tongues sweep back and up and hook at their ends | `cel` | showcase/cel |
| `cel_fire3_upburst` | a fire column bursting up: a small flick on the ground, a tongue that shoots up | `cel` | showcase/cel |
| `cel_fire3_slashball` | a rising, rolling fireball: a small flick sprouts, flares into an uneven crown and pops into a ball of a few big flattened billows of mixed sizes | `cel` | showcase/cel |
| `cel_fire3_geyser` | a fire geyser: a spark on the ground splashes flat, a white-hot jet shoots up out of the top and lifts off, its foot torn into hanging points | `cel` | showcase/cel |
| `cam2d_apply` | draws a Draw2D layer through a 2D camera (pan, zoom, roll) | `camera2d` | prompt, open, fuse, loom |
| `cam2d_to_screen` / `cam2d_to_world` | maps a world point to the screen and back (HUD labels, sparks on a moving drawing) | `camera2d` | prompt, open |
| `cam2d_mix` | an eased move between two set-ups, with zoom blended geometrically | `camera2d` | prompt, fuse |
| `cam2d_shake` | a frame shake from value noise (decay it on hits) | `camera2d` | hook, leftturn, fuse |
| `spark_head` | a white-hot flickering spark with a glow, a halo and turning rays | `sparks` | open, prompt, fuse, leftturn, loss, outro |
| `spark_particles` | sparks thrown off a moving head, falling and cooling from white to orange | `sparks` | open, prompt, fuse, leftturn, loss |
| `strokes_data` / `draw_strokes` | plotter line work drawn on by length, each stroke over its own time and ease, glowing where the pen just passed, dashed or solid, under a 2D camera with a hand tremor: one kernel for the whole drawing | `strokes` | open |
| `spark_shower_data` / `draw_spark_shower` | the same shower as a kernel, for a head throwing hundreds of sparks a frame: its path sampled once at the birth clock, drawn under a 2D camera | `sparks` | open |
| `spectrum_bars` / `spectrum_ring` | a track's spectrum as bars across a box (from the bottom, or mirrored about the middle) or radiating round a circle, coloured by level: `music(@m).spectrum(edit, n)` | `spectrum` | — |
| `wave_line` / `wave_bars` | a track's waveform as an oscilloscope line or mirrored bars: `music(@m).wave(edit, n, window)` | `spectrum` | — |
| `crop_marks` | a print sheet's corner crop marks (fly them out by animating the inset) | `print` | open, hook, outro, leftturn |
| `song_beat` / `song_time_of_beat` / `song_bar` | a song's beat and bar grid as continuous indices (land moves on beats, snap per beat) | `song` | every plate |
| `song_hit` | a drum hit's decaying pulse (kick, snare, hat, vocal onsets) for punches, flashes, shakes | `song` | hook, dense, loom, shoggoth, spacetime, leftturn |
| `song_line` / `song_line_at` / `song_word` | a sung line by its words, or the one sung now, with every word's times; one word of a line | `song` | prompt, loom, paperclips, shoggoth, open |
| `line_text` / `line_start` / `line_end` | a sung line's text (its words joined) and its start and end (its first and last word's): a line stores only its words | `song` | fuse, open |
| `song_nearest_beat` | the time of the beat nearest a moment (snap a cue to the beat) | `song` | open |
| `song_word_progress` / `song_line_chars` | how far a word (by syllables) or a line (in characters) is sung: karaoke wipes, typed-as-sung text | `song` | prompt, loom, paperclips, bureau |
| `noise1` / `noise3` / `fade` | smooth 1D and 3D value noise in -1..1 (wobble, drift, tremor; 3D: a field that boils over time), the lattice `hashn` hashes; the quintic fade they blend by | `numbers` | prompt, open, outro, hook, loom |
| `pt` `segment` `path` `poly` `rect` `arc` `ellipse` `cubic` `spline` `spline_closed` | shapes as flat point lists `[x0, y0, …]` in double precision (Catmull-Rom splines through points) | `paths` | open |
| `lengths` / `lengths32` / `point_at` / `resample` / `mix_paths` / `align_paths` / `sub_path` / `path_bounds` | measure a path, the point at a length along it, even resampling, morphs between any two paths (contours paired, points matched, start and winding chosen) | `paths` | open |
| `offset_path` / `octilinear` / `inside_path` | a path moved sideways with mitred corners, routed like a circuit trace (0/45/90° on a grid), point in polygon | `paths` | open |
| `color_rgba` / `color_mix` / `color_mix8` / `color_linear` | a colour as `[r, g, b, a]` with any alpha, blends in linear light or rounded to 8 bits (CSS), linear rgb | `color` | open |
| `stepped_value` | an instrument's value that rolls to each new step and creeps toward the next, with jitter (the P(doom) readout) | `numbers` | prompt, hook, loom, paperclips, shoggoth |
| `style_kits` | the style kits `Motion{style: @kit}` lowers to: each kit's palette, faces, animators and its plate, ornaments, screen and post layers as functions of the frame | `style` | — |
| `odometer` | a mechanical number in a monospace face: wheels rolling to a value with detents and carry | `film` | ascent |
| `diagram` / `Diagram` / `DBox` / `DArrow` / `DDim` | an engineering diagram drawn on: corner-bracketed boxes, routed arrows, dimension lines | `film` | — |
| `stroke` / `note` / `dimension` / `plot_text` / `lyric_row` / `camera_key` | a pen-plot scene written as a build program: each call places one stroke, note, dimension, written word, lyric row or camera key, timed on the music, collected at load for the layers to draw (stage-motion plot.md) | `plot` | open |
| `film_post` | the film's post chain: aberration, bloom with halation, the tone shoulder, vignette, grain, with frame shake, zoom, flash and fade | `film` | most plates |
| `detect_box` | a detector's HUD box following something: corner brackets, a signal tag, a sub-line, popping in and shrinking away | `film` | — |
| `text3d_presets` / `text3d_scene` | the Text3D presets: each its look and `build(c, s)`, filling a Scene3D round motion3d's Text3D node; `text3d_scene(c)` is what a Text3D layer draws | `text3d` | — |
| `layout_word` | a plain string laid out letter by letter by a font (each letter's centre, left edge, advance), for words drawn a letter at a time | `words` | spacetime |
| `slam` | grotesk scale impact, white-hot flash, trailing outline echoes and optional font axis punch | `kinetic` | kinetic showcase |
| `rise_letters` | laid-out letters rising and fading in with individual delays and optional slams | `kinetic` | kinetic showcase |
| `glide_text` / `fade_pose` / `fade_block` | eased line or block fade with an 18 px rise, optional word colour range, fade out and 10 px departure; no scale change | `kinetic` | makepad presentation |
| `dolly_cam` | continuous eased camera moves with slow live drift; interrupted moves keep their position | `kinetic` | makepad presentation |
| `glide_line` | eased arc-length line with a softly fading coloured tip, no particles or light bursts | `kinetic` | makepad presentation |
| `typed` | text typed on a plate clock, a live caret (optional soft opacity breath), token candidate pop-ups and probability bars; returns the caret | `kinetic` | kinetic showcase |
| `retrig` | a plate clock repeating a short interval before continuing from its last play | `kinetic` | kinetic showcase |
| `glitch_slices` | horizontal text slices displaced by deterministic noise | `kinetic` | kinetic showcase |
| `annotate` | a spark-drawn leader, end tick and a typed mono label | `kinetic` | kinetic showcase |
| `dim_line` | a dimension drawn on with perpendicular end ticks and a centred label | `kinetic` | kinetic showcase |
| `hud_frame` | crop marks flying in/out, a slide number and section, and a spark-drawn rule | `kinetic` | kinetic showcase |
| `roll_number` | mechanical digits with detents, carry, sign, fixed decimals and thousands separators, drawn directly | `kinetic` | kinetic showcase |
| `spark_line` | a polyline drawing by arc length, glowing behind its spark head and shedding particles | `kinetic` | kinetic showcase |
| `beat_cam` | a camera2d record with decaying zoom/roll kicks from explicit beat times and slow live drift | `kinetic` | kinetic showcase |
| `shutter` | staggered ink bars closing or revealing the whole frame | `kinetic` | kinetic showcase |
| `tear` | a jagged horizontal ink wipe with hot edges; a drawing callback slides the actual frame halves apart | `kinetic` | kinetic showcase |
| `beat_index` | the last explicit beat at or before a plate time, or -1 before the first | `kinetic` | kinetic showcase |
| `since` | elapsed plate seconds, held at zero before a cue | `kinetic` | kinetic showcase |
