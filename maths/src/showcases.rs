//! The books the app opens with.

pub struct Showcase {
    pub title: &'static str,
    pub about: &'static str,
    pub source: &'static str,
}

pub const SHOWCASES: [Showcase; 11] = [
    Showcase { title: "The Riemann Hypothesis", about: "Critical canyon, prime music, Speiser flow, quantum chaos", source: RIEMANN },
    Showcase { title: "The Living Compiler", about: "Waves, sampled by code made on the spot", source: LIVING_COMPILER },
    Showcase { title: "The Missing Point", about: "Algebra that says where it holds", source: MISSING_POINT },
    Showcase { title: "Surfaces You Can Hold", about: "A knot, a gyroid, a bottle, a crystal", source: SURFACES },
    Showcase { title: "Chaotic Dynamics", about: "The Lorenz attractor and its parameter", source: CHAOS },
    Showcase { title: "Physical Reality", about: "Units, constants and uncertainty", source: UNITS },
    Showcase { title: "Complex Landscapes", about: "Zeros, poles and the phase between them", source: COMPLEX },
    Showcase { title: "Rules and Networks", about: "Automata, and a net that grows by a rule", source: RULES },
    Showcase { title: "Drawing with Mathematics", about: "Pictures made by functions", source: DRAWING },
    Showcase { title: "Calculus and Series", about: "Exact answers, and how series reach them", source: CALCULUS },
    Showcase { title: "World, Sound and Score", about: "Great circles, harmonics, a melody", source: WORLD },
];

const RIEMANN: &str = r##"# The Riemann Hypothesis

Zeta adds up powers of the whole numbers: $1 + 1/2^s + 1/3^s$ and so on. Its input $s = \sigma + i t$ is a point of a plane, $\sigma$ across and $t$ up. Riemann asked in 1859 where in the strip $0 < \sigma < 1$ zeta is zero, and guessed: only on the middle line, $\sigma = 1/2$. Nobody has proved it, and nobody has found a zero anywhere else.

## The critical canyon

The surface stands $\log(1 + |\zeta(s)|)$ high, so it touches the floor exactly where zeta is zero. Its colour is the angle of $\zeta(s)$, and each thin ring is twice as high as the one below it. The sheet of glass stands on the middle line, and a gold pin marks each place where the canyon reaches the ground under it.

heights = table(|k| n(im(zeta_zero(k))), 1..=5)

canyon = |t| ln(1 + abs(zeta(0.5 + i*t)))

  show(
    complex_plot_3d(|s| zeta(s), (-0.2 + 0*i)..(1.3 + 35*i), {points: [92, 336], mesh: [[1/2], []], box_ratios: [1.1, 2.2, 0.7], view_point: [2.3, -1.3, 1.45], axes_label: ["σ", "t", "|ζ|"]}),
    graphics_3d([
      polygon([[0.5, 0, 0], [0.5, 35, 0], [0.5, 35, 1.75], [0.5, 0, 1.75]], {color: #2ce0b8, opacity: 0.22}),
      line([[0.5, 0, 0], [0.5, 0, 1.75], [0.5, 35, 1.75], [0.5, 35, 0], [0.5, 0, 0]], {color: #2ce0b8, width: 2}),
      line(table(|t| [0.5, t, 0.02 + canyon(t)], (0..=35).step(0.1)), {color: #7ff5dc, width: 4}),
      heights.map(|t| line([[0.5, t, 0], [0.5, t, 1.75]], {color: #ffc83d, width: 4})),
      heights.map(|t| sphere([0.5, t, 1.75], 0.62, {color: #ffc83d})),
      heights.map(|t| sphere([0.5, t, 0.04], 0.4, {color: #ffc83d}))]))

Turn it by hand and look along the glass. The pins stand at 14.13, 21.02, 25.01, 30.42 and 32.94.

## The Hardy Z-ribbon

On the middle line zeta can be turned by a known angle until it is a real number. That is $riemann_siegel_z(t)$, the first curve, and wherever it crosses the axis there is a zero. The second curve is the size of zeta on the line $\sigma$ of the slider.

sigma = slider(0.50, 0.15..0.90, 0.01)

  plot(|t| [riemann_siegel_z(t), abs(zeta(sigma + i*t))], 0..38, {range: -3.5..4.5, grid: true, aspect: 0.42})

At 0.50 the second curve comes down to the axis at every zero. Move the slider a hair to either side: it lifts off, everywhere at once. The hypothesis says that it never comes down again, however far up you go.

## Break the hypothesis

The staircase climbs by $\log(p)$ at every power of a prime $p$. Riemann built it out of waves, one for each zero. With $waves$ zeros the smooth curve already finds the steps at 2, 3, 5, 7, 11.

waves = slider(30, 1..50, 1)

rogue = slider(0.50, 0.50..0.85, 0.01)

  plot(|x| [chebyshev_psi(x), explicit_psi(x, waves), explicit_psi(x, waves, rogue, 18.0)], 2..48, {grid: true, aspect: 0.46})

The third curve has one zero too many, at $\sigma + 18 i$. Take the straight line $x$ away and look farther out to see what it does.

  plot(|x| [chebyshev_psi(x) - x, explicit_psi(x, waves, rogue, 18.0) - x], 2..400, {range: -26..26, colors: [#4cc9f0, #ff6b6b], grid: true, aspect: 0.36})

Slide $rogue$ away from 0.50 and its wave grows like $x^\sigma$ until it drowns the primes. They keep the order they have because no zero stands out of line, as far as anyone knows.

Now listen. Each of the first ten zeros is a string of its own pitch, and a zero farther up plays softer. The rogue is an eleventh string that swells as it leaves the line.

tones = table(|k| n(im(zeta_zero(k))), 1..=10)

strings = |t| total(tones.map(|f| sin(40*pi*f*t)*14/f))/7

intruder = |t| (exp(5*(rogue - 0.5)*t) - 1)*sin(720*pi*t)/3

chord = |t| 0.6*exp(-1.1*t)*(strings(t) + intruder(t))

  audio_generate(chord, 0..2.5, {sample_rate: 8000})

  audio_generate(chord, 0..2.5, {sample_rate: 8000, view: "spectrogram"})

## Speiser's theorem (1934)

Let water run uphill on the landscape of $\log|\zeta(s)|$. Every zero is a spring that sends it out on all sides. Where two streams meet and part stands a saddle, and saddles are the zeros of the slope $\zeta'(s)$.

uphill = |x, y| [re(log_zeta_deriv(x + i*y)), -im(log_zeta_deriv(x + i*y))]

  show(
    complex_plot(|s| zeta(s), (0.0 + 10*i)..(1.4 + 28*i), {points: [180, 700], aspect: 1.15}),
    stream_plot(uphill, 0.0..1.4, 10..28, {stream_points: 34, stream_style: white}),
    graphics([
      line([[0.5, 10], [0.5, 28]], {color: #ffc83d, width: 1.5}),
      point(take(heights, 3).map(|t| [0.5, t]), {color: #ffc83d, size: 13})]))

Andreas Speiser proved in 1934 that Riemann's guess says the same as this: left of the middle line, for $0 < \sigma < 1/2$, there is no saddle at all.

## Quantum chaos

How far apart are the zeros? Divide every gap by the average one at its height, so that the mean is 1, and count.

zeros = table(|k| n(im(zeta_zero(k))), 1..=80)

gaps = table(|k| n((zeros[k + 1] - zeros[k])*ln(zeros[k]/(2*pi))/(2*pi)), 0..=78)

  show(
    histogram(gaps, 12, "pdf"),
    plot(|s| [exp(-s), 32/pi**2*s**2*exp(-4*s**2/pi)], 0..3, {colors: [#ff6b6b, #ffc83d]}),
    {plot_range: [[0, 3], [0, 1.45]], grid: true, aspect: 0.46})

Points thrown at random would follow the falling curve, with many almost on top of each other. The zeros follow the hill: they push each other away. The energies of a heavy atomic nucleus do the same, and so do the eigenvalues of a large random matrix. Why the primes should know about that is an open question.

## Count the zeros

Cauchy found a way to count zeros without looking for one. Walk around a rectangle and add up $\zeta'(s)/\zeta(s)$ on the way: the sum is $2 \pi i$ for every zero inside. This rectangle goes from 0.1 to 0.9 across and from 1 to $T$ up.

T = slider(23.0, 10..34, 0.5)

  show(
    complex_plot(|s| zeta(s), (0 + 0*i)..(1 + 35*i), {points: [120, 480], aspect: 0.5}),
    graphics([
      line([[0.1, 1], [0.9, 1], [0.9, T], [0.1, T], [0.1, 1]], {color: white, width: 3}),
      point(heights.map(|t| [0.5, t]), {color: #ffc83d, size: 11})]))

up = n_integrate(|y| i*log_zeta_deriv(0.9 + i*y), 1..T)

back = n_integrate(|x| log_zeta_deriv(x + i*T), 0.9..0.1)

down = n_integrate(|y| i*log_zeta_deriv(0.1 + i*y), T..1)

across = n_integrate(|x| log_zeta_deriv(x + i), 0.1..0.9)

  n(re((up + back + down + across)/(2*pi*i)))

Slide $T$ past 14.13, 21.02, 25.01, 30.42: the count goes up by one each time, a whole number out of four integrals. Computers have checked the first ten trillion zeros, and every one stood on the line.
"##;

const LIVING_COMPILER: &str = r##"# The Living Compiler

Two sources send circular waves across a pond. Each picture here is sampled by machine code that was compiled from the formula when this page opened. Move a slider, or drag a number in a formula: the numbers change, the code stays.

## Waves on a pond

k = slider(3.2, 1..10, 0.05)

d = slider(2.4, 0..5, 0.05)

shift = slider(0, 0..6.28, 0.04)

ripple = |r| cos(k*r - shift)

wave = |x, y| ripple(sqrt((x - d)**2 + y**2)) + ripple(sqrt((x + d)**2 + y**2))

  density_plot(wave, -8..8, -5..5, {points: [640, 400], color_function: [#7fe3ff, #2a8fc0, #10202f, #b07a10, #ffd866]})

## A line through the waves

Along the line through both sources the waves cross and make a standing wave. The third curve adds the harmonics of a plucked string.

pluck = |x| sin(k*x - shift) + sin(2*k*x - shift)/2 + sin(3*k*x - shift)/3

  plot(|x| [wave(x, 0), wave(x, 3), pluck(x) - 4], -8..8, {grid: true, aspect: 0.42})

## The same waves as a surface

The same function as a surface, from the same source text.

  plot_3d(wave, -5..5, -5..5, {color: "ocean", points: 160, box_ratios: [1, 1, 0.22], mesh: 0})
"##;

const MISSING_POINT: &str = r##"# The Missing Point

A quotient can equal a sum almost everywhere. This page keeps track of the one place where it does not.

## A hole in a line

a = slider(1, -2..2, 0.05)

f = |x| (x**2 - a**2)/(x - a)

  plot(f, -3..3, {grid: true, aspect: 0.5})

Slide $a$ and watch the hollow point glide along the line: there $f$ has no value. Simplifying keeps that in mind.

  simplify((x**2 - b**2)/(x - b))

## Step by step

Step by step, each line equals the one above it wherever both have a value.

> (x**2 - a**2)/(x - a)
> = (x - a)*(x + a)/(x - a) -- a difference of two squares
> = x + a -- cancel the common factor

As a statement about every $x$ it is false, and here is the point that refutes it.

> f(x) == x + a

## Gaps and walls

Some functions have a gap that can be filled, some have a wall.

  plot(|x| [sin(4*x)/x, 1/(x - a)], -3..3, {range: -4..5, grid: true, aspect: 0.5})

  limit(|x| sin(4*x)/x, 0)
"##;

const SURFACES: &str = r##"# Surfaces You Can Hold

Drag to turn, scroll to come closer.

## A knotted tube

A tube winds twice around a ring while it passes three times through it.

r = slider(0.42, 0.1..0.7, 0.01)

w = |u| 2 + cos(3*u)

s = |u| sqrt(4*w(u)**2 + 9)

knot = |u, v| [
  (w(u) + r*cos(v)*cos(3*u))*cos(2*u) + r*sin(v)*(3*sin(2*u) - 2*w(u)*sin(3*u)*cos(2*u))/s(u),
  (w(u) + r*cos(v)*cos(3*u))*sin(2*u) - r*sin(v)*(3*cos(2*u) + 2*w(u)*sin(3*u)*sin(2*u))/s(u),
  sin(3*u)*(1 + r*cos(v)) + 2*r*sin(v)*w(u)*cos(3*u)/s(u)]

  parametric_plot_3d(knot, 0..2*pi, 0..2*pi, {color: "twilight", points: [480, 40], mesh: 40})

## The gyroid

Fill space with waves and keep the points where they cancel. What is left cuts all of space into two halves of the same shape, and appears in butterfly wings and printed bones: the gyroid.

gyroid = |x, y, z| sin(x)*cos(y) + sin(y)*cos(z) + sin(z)*cos(x)

  contour_plot_3d(|x, y, z| gyroid(x, y, z) == 0, -2*pi..2*pi, -2*pi..2*pi, -2*pi..2*pi, {points: 56, color: "twilight", mesh: 0})

## One side, and no pressure

Klein's bottle has one side only: its neck passes through its wall to become the inside.

bottle = |u, v| [
  -2/15*cos(u)*(3*cos(v) - 30*sin(u) + 90*cos(u)**4*sin(u) - 60*cos(u)**6*sin(u) + 5*cos(u)*cos(v)*sin(u)),
  2/15*(3 + 5*cos(u)*sin(u))*sin(v),
  1/15*sin(u)*(3*cos(v) - 3*cos(u)**2*cos(v) - 48*cos(u)**4*cos(v) + 48*cos(u)**6*cos(v) - 60*sin(u) + 5*cos(u)*cos(v)*sin(u) - 5*cos(u)**3*cos(v)*sin(u) - 80*cos(u)**5*cos(v)*sin(u) + 80*cos(u)**7*cos(v)*sin(u))]

A soap film in a bent wire has no pressure on either side. Enneper found this one in 1864.

enneper = |u, v| [u - u**3/3 + u*v**2, v - v**3/3 + v*u**2, u**2 - v**2]

  graphics_row([
    parametric_plot_3d(bottle, 0..pi, 0..2*pi, {color: "ocean", points: [160, 64], mesh: 16, view_point: [1.1, -3, 0.5]}),
    parametric_plot_3d(enneper, -2..2, -2..2, {color: "viridis", points: 90, mesh: 18})])

## A diamond

In a diamond every atom holds four others, at equal angles.

corners = flatten(table(|x, y, z| [2*x, 2*y, 2*z], 0..=3, 0..=3, 0..=3), 2)

sites = select(corners, |p| total(p) % 4 == 0)

arms = [[1, 1, 1], [1, -1, -1], [-1, 1, -1], [-1, -1, 1]]

inside = |p| min(p) >= 0 && max(p) <= 6

bonds = select(flatten(table(|p, arm| [p, p + arm], sites, arms), 1), |bond| inside(bond[1]))

  graphics_3d([
    sites.map(|p| sphere(p, 0.42, {color: #4cc9f0})),
    union(bonds.map(last)).map(|p| sphere(p, 0.34, {color: #f7b801})),
    bonds.map(|bond| cylinder(bond, 0.1, {color: #9fb3c8}))], {boxed: false})
"##;

const CHAOS: &str = r##"# Chaotic Dynamics

Lorenz reduced the weather to three numbers and found that it never repeats. Slide $rho$: below 24.7 the path spirals into rest, above it the wings open.

## Two wings

rho = slider(28, 10..45, 0.1)

lorenz = |t, x, y, z| [10*(y - x), x*(rho - z) - y, x*y - 8/3*z]

flow = ndsolve(lorenz, [1, 1, 20], 0..40)

path = table(|t| [flow[0](t), flow[1](t), flow[2](t)], (0..=40).step(0.0125))

  graphics_3d(table(|k| tube(take(path, [k + 1, min(k + 17, 3201)]), 0.16, {color: color_data("inferno", 0.25 + 0.75*k/3200)}), (0..=3184).step(16)),
    {boxed: true, axes: true, view_point: [1.7, -2.2, 0.7]})

## Two paths

Start a second path a hundred thousandth away. For a while nobody can tell them apart; then they have nothing in common.

other = ndsolve(lorenz, [1.00001, 1, 20], 0..40)

  plot(|t| [flow[0](t), other[0](t)], 0..40, {grid: true, aspect: 0.36, axes_label: ["t", "x"]})
"##;

const UNITS: &str = r##"# Physical Reality

Quantities carry their units through every step, and exact constants stay exact. Pack the Earth into a black hole and its radius is

  (2*u.G*u.M_earth/u.c**2).to("mm")

A tenth of a volt here, five ohms there: the uncertainty comes along.

  (plus_minus(10, 0.1)*u.V/(plus_minus(220, 5)*u.ohm)).to("mA")

Scales with a zero of their own, and logarithmic ones:

  qty(100, "°C").to("°F")

  qty(20, "dBm").to("mW")

One gram of anything holds

  (1*u.g*u.c**2).to("TJ")

## To the nearest star

b = slider(0.95, 0.1..0.999, 0.001)

stretch = |v| 1/sqrt(1 - v**2)

distance = 4.2465*u.ly

On Earth's clock, and on the traveller's:

  (distance/(b*u.c)).to("yr")

  (distance/(b*u.c*stretch(b))).to("yr")

  plot(|v| [stretch(v), 1], 0..0.995, {grid: true, aspect: 0.42, axes_label: ["v / c", "stretch"], colors: [#f7b801, #4cc9f0]})

A quantity of the wrong kind is an error with a reason, not a number.

  3*u.m + 5*u.s
"##;

const COMPLEX: &str = r##"# Complex Landscapes

Height is the size of a function, colour its angle. Around a zero the colours turn once, around a pole once backwards. This one has three zeros and a pole; drag the pole in the flat picture below.

## Three zeros and a pole

pole = [0, -0.5]

f = |z| (z**3 - 1)/(z - pole[0] - pole[1]*i)

  complex_plot_3d(f, (-2 - 2*i)..(2 + 2*i), {points: 260, mesh: 0, view_point: [1.4, -2.0, 1.7]})

  show(complex_plot(f, (-2 - 2*i)..(2 + 2*i)), graphics([locator("pole", pole)]))

## What flows between

A field of arrows: a source, a sink, and what flows between them.

pull = slider(1, -1..2, 0.05)

spring = |x, y| [x, y]/(x**2 + y**2 + 0.05)

field = |x, y| spring(x + 1, y) - pull*spring(x - 1, y)

  graphics_grid([
    [vector_plot(field, -2..2, -2..2, {points: 21, color: "viridis", title: "source and sink"}), complex_plot(|z| sin(z), 4, {title: sin(z)})],
    [complex_plot(|z| z**5 - 1, 1.6, {title: z**5 - 1}), complex_plot(|z| exp(1/z), 0.6, {title: exp(1/z)})]])
"##;

const RULES: &str = r##"# Rules and Networks

A cell looks at itself and its two neighbours, and a number below 256 says what it becomes. Rule 30 makes noise from one black cell. Slide the number and see the other rules.

code = slider(30, 0..255, 1)

rows = slider(120, 8..240, 4)

cells = |states, dark, light| graphics([raster(reverse(states), [[0, 0], [length(states[0]), length(states)]], [0, 1], [dark, light])])

  cells(cellular_automaton(code, [[1], 0], rows), #10202f, #7fe3ff)

Rule 110 only ever grows to the left. Among its triangles run lines that meet, stop or pass through each other, and out of such meetings one can build a computer.

  cells(cellular_automaton(110, [[1], 0], 2*rows).map(|row| take(row, 2*rows + 1)), #1e1720, #ffd866)

## Space out of nothing

Here is a rule for relations instead of cells: wherever two of them share their first element, $\{x, y\}$ and $\{x, z\}$, four take their place and bring one new element $w$. No distance, no direction, no space: only what is connected to what.

grow = rule([[x, y], [x, z]], [[x, z], [x, w], [y, w], [z, w]])

steps = slider(9, 1..13, 1)

state = hypergraph_evolve(grow, [[1, 1], [1, 1]], steps, "final_state")

  graph_plot_3d(hypergraph_edges(state))

  length(state)

A sheet crumples itself out of the rule. Is it one? Walk $r$ steps from an element and count how many you can reach: on a line about $r$, on a sheet $r^2$, in space $r^3$. The power is the dimension, and nobody had to say what space is.

big = hypergraph_evolve(grow, [[1, 1], [1, 1]], 14, "final_state")

  table(|r| hypergraph_dimension(big, r), 1..=6)

## A sphere out of triangles

Each triangle gives way to three, whose new corners rise to the sphere.

generation = slider(3, 0..4, 1)

rise = |a, b| {
  let m = a + b
  n(2/norm(m))*m
}

split = |t| [
  [t[0], rise(t[0], t[1]), rise(t[2], t[0])],
  [t[1], rise(t[1], t[2]), rise(t[0], t[1])],
  [t[2], rise(t[2], t[0]), rise(t[1], t[2])]]

seed = flatten(table(|x, y, z| [[2*x, 0, 0], [0, 2*y, 0], [0, 0, 2*z]], [-1, 1], [-1, 1], [-1, 1]), 2)

net = nest(|triangles| flatten(triangles.map(split), 1), seed, generation)

edges = union(flatten(net.map(|t| [sort([t[0], t[1]]), sort([t[1], t[2]]), sort([t[2], t[0]])]), 1))

  graphics_3d([
    edges.map(|ends| cylinder(ends, 0.05/(1 + generation), {color: #5b7c99})),
    union(flatten(edges, 1)).map(|p| sphere(p, 0.17/(1 + generation), {color: color_data("inferno", 0.45 + 0.13*(p[2] + 2))}))], {boxed: false})
"##;

const DRAWING: &str = r##"# Drawing with Mathematics

A picture is a value like any other. Formulas make it, and functions take its parts and give new ones.

## A rose and a mandala

petals = slider(7, 2..13, 1)

turns = slider(4, 1..9, 1)

rose = table(|t| n(cos(petals*t/turns)*[cos(t), sin(t)]), (0..=2*pi*turns).step(pi/180))

turned = |p, angle| n([cos(angle)*p[0] - sin(angle)*p[1], sin(angle)*p[0] + cos(angle)*p[1]])

petal = |angle| [[0.12, 0], [0.9, 0.75], [1.25, -0.2], [0.55, -0.62]].map(|p| turned(p, angle))

mandala = |draw| graphics(table(|k| draw(petal(2*pi*k/24), hue(k/24, 0.65, 1)), 0..=23))

  graphics_row([graphics([line(rose, {color: #4cc9f0, width: 2})]), mandala(|p, color| bezier_curve(p, {color: color, width: 2}))])

## One function for every petal

The mandala asks a function how to draw each petal. Give it another one, and every curve turns to glass.

  mandala(|p, color| polygon(p, {fill: color, opacity: 0.22, edge: white}))

## Three corners, one circle

Drag the corners. The circle through them follows, and so does its radius.

A = [-1.6, -0.9]

B = [1.8, -0.6]

C = [0.3, 1.5]

square = |p| p[0]**2 + p[1]**2

centre = |p, q| [q[1]*square(p) - p[1]*square(q), p[0]*square(q) - q[0]*square(p)]/(2*(p[0]*q[1] - p[1]*q[0]))

middle = n(A + centre(B - A, C - A))

radius = norm(A - middle)

  graphics([
    circle(middle, radius, {color: #f7b801, width: 2}), point(middle, {color: #f7b801}),
    polygon([A, B, C], {color: #4cc9f0, opacity: 0.18}), line([A, B, C, A], {color: #4cc9f0, width: 2}),
    locator("A", A), locator("B", B), locator("C", C)], {plot_range: [[-4, 4], [-2.6, 2.8]], axes: true, grid: true})
"##;

const CALCULUS: &str = r##"# Calculus and Series

Exact answers first, then the sums that come close to them.

## Exact answers

  diff(x**2*sin(x), x)

  integrate(|x| x**2*exp(-x), 0..inf)

  integrate(1/(1 + x**2), x)

  limit(|n| (1 + 1/n)**n, inf)

  normal(series(|x| exp(x)*cos(x), 0, 5))

> diff(sin(x)**2, x) == 2*sin(x)*cos(x)

## One point, farther and farther

A Taylor polynomial knows a function at one point only, and yet each term carries it further out.

order = slider(5, 0..14, 1)

sine = |x| sum(|j| (-1)**j*x**(2*j + 1)/factorial(2*j + 1), 0..=order)

cosine = |x| sum(|j| (-1)**j*x**(2*j)/factorial(2*j), 0..=order)

  plot(|x| [sin(x), sine(x)], -14..14, {range: -2.2..2.2, grid: true, aspect: 0.4})

  plot(|x| [cos(x), cosine(x)], -14..14, {range: -2.2..2.2, grid: true, aspect: 0.4, colors: [#2fa77c, #c94a7a]})

## Phase space

A pendulum, drawn as angle against speed. Around the middle it swings; far out it goes over the top.

damping = slider(0.15, 0..1, 0.01)

  vector_plot(|x, v| [v, -sin(x) - damping*v], -7..7, -4..4, {points: [31, 19], color: "inferno", aspect: 0.57})
"##;

const WORLD: &str = r##"# World, Sound and Score

The shortest way from Amsterdam to Tokyo passes over the north of Siberia. On a flat map a great circle bends.

amsterdam = [52.31, 4.76]

tokyo = [35.55, 139.78]

san_francisco = [37.62, -122.38]

  geo_graphics([
    geo_path([amsterdam, tokyo], {color: #f7b801, width: 2}),
    geo_path([tokyo, san_francisco], {color: #4cc9f0, width: 2}),
    geo_path([san_francisco, amsterdam], {color: #ef476f, width: 2}),
    geo_marker(amsterdam, "Amsterdam"), geo_marker(tokyo, "Tokyo"), geo_marker(san_francisco, "San Francisco")], {geo_range: [[-58, -180], [80, 180]]})

way = |p, q| geo_distance(geo_position(p), geo_position(q))

trip = way(amsterdam, tokyo) + way(tokyo, san_francisco) + way(san_francisco, amsterdam)

  (trip/(900*u.km/u.h)).to("h")

## A string and its overtones

decay = slider(5, 1..12, 0.1)

tone = |t| exp(-decay*t)*(sin(880*pi*t) + sin(1760*pi*t)/2 + sin(2640*pi*t)/3 + sin(3520*pi*t)/4)

  audio_generate(|t| 0.5*tone(t), 0..0.6, {sample_rate: 8000})

  audio_generate(|t| 0.4*sin(2*pi*(200*t + 1500*t**2)) + 0.3*sin(2*pi*(3000*t - 1100*t**2)), 0..1, {sample_rate: 8000, view: "spectrogram"})

## Numbers that sing

Fibonacci's numbers, eight notes of a major scale.

fib = nest(|xs| append(xs, xs[-1] + xs[-2]), [1, 1], 22)

major = [0, 2, 4, 5, 7, 9, 11, 12]

  sound(fib.map(|k| sound_note(major[k % 8], when(k % 2 == 0, 1, 1/2))), {tempo: 108})
"##;

#[cfg(test)]
mod tests {
    use super::*;
    use makepad_maths_core::doc::{BlockKind, Book, Document, Outcome};
    use makepad_maths_core::graphics::Graphic;
    use makepad_maths_core::{Expr, MathsError};

    #[test]
    fn every_showcase_has_its_values() {
        let mut wrong = String::new();
        for (i, show) in SHOWCASES.iter().enumerate() {
            let book = Book::with_registry(Document::parse(show.source), crate::kernels::registry());
            let mut pictures = 0;
            for (_, b) in book.document().blocks() {
                let outcome = book.outcome(b.id).unwrap();
                let bad = match outcome {
                    Outcome::Nothing => false,
                    Outcome::Value(v) => {
                        pictures += usize::from(matches!(v.expr, Expr::Graphic(_)));
                        let drawn = matches!(b.kind, BlockKind::Equation(_)) && crate::engine::is_picture(&b.text);
                        !v.diagnostics.is_empty() || drawn && !matches!(v.expr, Expr::Graphic(_))
                    }
                    Outcome::Values(v) => v.iter().any(Result::is_err),
                    Outcome::Claims(c) => c.iter().any(Result::is_err),
                    // The units' page adds a length and a time to show what comes of it.
                    Outcome::Failed(MathsError::Dimension { .. }) => false,
                    Outcome::Failed(_) | Outcome::Contradiction(_) | Outcome::Blocked(_) => true,
                };
                if bad {
                    let shown: String = format!("{outcome:?}").chars().take(260).collect();
                    wrong += &format!("\n{}: {}\n    {shown}\n", show.title, b.text.trim().chars().take(90).collect::<String>());
                }
            }
            if pictures == 0 {
                wrong += &format!("\n{i}: no picture\n");
            }
        }
        assert!(wrong.is_empty(), "{wrong}");
    }

    #[test]
    fn the_world_page_has_a_map_a_sound_and_a_score() {
        let book = Book::with_registry(Document::parse(WORLD), crate::kernels::registry());
        let kinds: Vec<u8> = book.document().blocks().filter_map(|(_, b)| match book.outcome(b.id) {
            Some(Outcome::Value(v)) => match &v.expr {
                Expr::Graphic(g) => Some(match **g {
                    Graphic::Geo(_) => 0,
                    Graphic::Audio(_) => 1,
                    Graphic::Score(_) => 2,
                    _ => 3,
                }),
                _ => None,
            },
            _ => None,
        }).collect();
        assert_eq!(kinds, [0, 1, 1, 2]);
    }
}
