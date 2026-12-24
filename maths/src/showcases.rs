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
    Showcase { title: "Drawing with Mathematics", about: "Pictures that rules rewrite", source: DRAWING },
    Showcase { title: "Calculus and Series", about: "Exact answers, and how series reach them", source: CALCULUS },
    Showcase { title: "World, Sound and Score", about: "Great circles, harmonics, a melody", source: WORLD },
];

const RIEMANN: &str = r##"# The Riemann Hypothesis

Zeta adds up powers of the whole numbers: $1 + 1/2^s + 1/3^s$ and so on. Its input $s = \sigma + i t$ is a point of a plane, $\sigma$ across and $t$ up. Riemann asked in 1859 where in the strip $0 < \sigma < 1$ zeta is zero, and guessed: only on the middle line, $\sigma = 1/2$. Nobody has proved it, and nobody has found a zero anywhere else.

## The critical canyon

The surface stands $\log(1 + |\zeta(s)|)$ high, so it touches the floor exactly where zeta is zero. Its colour is the angle of $\zeta(s)$, and each thin ring is twice as high as the one below it. The sheet of glass stands on the middle line, and a gold pin marks each place where the canyon reaches the ground under it.

heights = Table[N[Im[ZetaZero[k]]], {k, 1, 5}];

  Show[
    ComplexPlot3D[Zeta[s], {s, -0.2 + 0 I, 1.3 + 35 I}, PlotPoints -> {92, 336}, Mesh -> {{1/2}, {}}, BoxRatios -> {1.1, 2.2, 0.7}, ViewPoint -> {2.3, -1.3, 1.45}, AxesLabel -> {"σ", "t", "|ζ|"}],
    Graphics3D[{
      {Opacity[0.22], RGBColor["#2CE0B8"], Polygon[{{0.5, 0, 0}, {0.5, 35, 0}, {0.5, 35, 1.75}, {0.5, 0, 1.75}}]},
      {RGBColor["#7FF5DC"], AbsoluteThickness[4], Line[Table[{0.5, t, 0.02 + Log[1 + Abs[Zeta[0.5 + I t]]]}, {t, 0, 35, 0.1}]]},
      {RGBColor["#2CE0B8"], AbsoluteThickness[2], Line[{{0.5, 0, 0}, {0.5, 0, 1.75}, {0.5, 35, 1.75}, {0.5, 35, 0}, {0.5, 0, 0}}]},
      {RGBColor["#FFC83D"], AbsoluteThickness[4], Map[Line[{{0.5, #, 0}, {0.5, #, 1.75}}] &, heights]},
      {RGBColor["#FFC83D"], Map[Sphere[{0.5, #, 1.75}, 0.62] &, heights], Map[Sphere[{0.5, #, 0.04}, 0.4] &, heights]}}]]

Turn it by hand and look along the glass. The pins stand at 14.13, 21.02, 25.01, 30.42 and 32.94.

## The Hardy Z-ribbon

On the middle line zeta can be turned by a known angle until it is a real number. That is $RiemannSiegelZ[t]$, the first curve, and wherever it crosses the axis there is a zero. The second curve is the size of zeta on the line $\sigma$ of the slider.

sigma = 0.50 from 0.15 to 0.90 step 0.01

  Plot[{RiemannSiegelZ[t], Abs[Zeta[sigma + I t]]}, {t, 0, 38}, PlotRange -> {-3.5, 4.5}, GridLines -> True, AspectRatio -> 0.42]

At 0.50 the second curve comes down to the axis at every zero. Move the slider a hair to either side: it lifts off, everywhere at once. The hypothesis says that it never comes down again, however far up you go.

## Break the hypothesis

The staircase climbs by $\log(p)$ at every power of a prime $p$. Riemann built it out of waves, one for each zero. With $nz$ zeros the smooth curve already finds the steps at 2, 3, 5, 7, 11.

nz = 30 from 1 to 50 step 1

sigmaRogue = 0.50 from 0.50 to 0.85 step 0.01

  Plot[{ChebyshevPsi[x], ExplicitPsi[x, nz], ExplicitPsi[x, nz, sigmaRogue, 18.0]}, {x, 2, 48}, GridLines -> True, AspectRatio -> 0.46]

The third curve has one zero too many, at $\sigma + 18 i$. Take the straight line $x$ away and look farther out to see what it does.

  Plot[{ChebyshevPsi[x] - x, ExplicitPsi[x, nz, sigmaRogue, 18.0] - x}, {x, 2, 400}, PlotRange -> {-26, 26}, PlotStyle -> {RGBColor["#4CC9F0"], RGBColor["#FF6B6B"]}, GridLines -> True, AspectRatio -> 0.36]

Slide $sigmaRogue$ away from 0.50 and its wave grows like $x^\sigma$ until it drowns the primes. They keep the order they have because no zero stands out of line, as far as anyone knows.

Now listen. Each of the first ten zeros is a string of its own pitch, and a zero farther up plays softer. The rogue is an eleventh string that swells as it leaves the line.

tones = Table[N[Im[ZetaZero[k]]], {k, 1, 10}];

chord(t) = Exp[-1.1 t] Sum[Sin[40 Pi tones[[k]] t] 14/tones[[k]], {k, 1, 10}]/7 + (Exp[5 (sigmaRogue - 0.5) t] - 1) Exp[-1.1 t] Sin[720 Pi t]/3

  Audio[{Table[0.6 chord(t), {t, 0, 2.5, 1/8000}]}, SampleRate -> 8000]

  Audio[{Table[0.6 chord(t), {t, 0, 2.5, 1/8000}]}, SampleRate -> 8000, View -> "Spectrogram"]

## Speiser's theorem (1934)

Let water run uphill on the landscape of $\log|\zeta(s)|$. Every zero is a spring that sends it out on all sides. Where two streams meet and part stands a saddle, and saddles are the zeros of the slope $\zeta'(s)$.

  Show[
    ComplexPlot[Zeta[s], {s, 0.0 + 10 I, 1.4 + 28 I}, PlotPoints -> {180, 700}, AspectRatio -> 1.15],
    StreamPlot[{Re[LogZetaDeriv[x + I y]], -Im[LogZetaDeriv[x + I y]]}, {x, 0.0, 1.4}, {y, 10, 28}, StreamPoints -> 34, StreamStyle -> White],
    Graphics[{RGBColor["#FFC83D"], AbsoluteThickness[1.5], Line[{{0.5, 10}, {0.5, 28}}], AbsolutePointSize[13], Point[Table[{0.5, Im[ZetaZero[k]]}, {k, 1, 3}]]}]]

Andreas Speiser proved in 1934 that Riemann's guess says the same as this: left of the middle line, for $0 < \sigma < 1/2$, there is no saddle at all.

## Quantum chaos

How far apart are the zeros? Divide every gap by the average one at its height, so that the mean is 1, and count.

zeros = Table[N[Im[ZetaZero[k]]], {k, 1, 80}];

gaps = Table[(zeros[[k + 1]] - zeros[[k]]) Log[zeros[[k]]/(2 Pi)]/(2 Pi), {k, 1, 79}];

  Show[Histogram[gaps, 12, "PDF"], Plot[{Exp[-s], (32/Pi^2) s^2 Exp[-4 s^2/Pi]}, {s, 0, 3.0}, PlotStyle -> {RGBColor["#FF6B6B"], RGBColor["#FFC83D"]}], PlotRange -> {{0, 3}, {0, 1.45}}, GridLines -> True, AspectRatio -> 0.46]

Points thrown at random would follow the falling curve, with many almost on top of each other. The zeros follow the hill: they push each other away. The energies of a heavy atomic nucleus do the same, and so do the eigenvalues of a large random matrix. Why the primes should know about that is an open question.

## Count the zeros

Cauchy found a way to count zeros without looking for one. Walk around a rectangle and add up $\zeta'(s)/\zeta(s)$ on the way: the sum is $2 \pi i$ for every zero inside. This rectangle goes from 0.1 to 0.9 across and from 1 to $T$ up.

T = 23.0 from 10 to 34 step 0.5

  Show[
    ComplexPlot[Zeta[s], {s, 0 + 0 I, 1 + 35 I}, PlotPoints -> {120, 480}, AspectRatio -> 0.5],
    Graphics[{White, AbsoluteThickness[3], Line[{{0.1, 1}, {0.9, 1}, {0.9, T}, {0.1, T}, {0.1, 1}}],
      RGBColor["#FFC83D"], AbsolutePointSize[11], Point[Map[{0.5, #} &, heights]]}]]

right = NIntegrate[I LogZetaDeriv[0.9 + I y], {y, 1, T}]

top = NIntegrate[LogZetaDeriv[x + I T], {x, 0.9, 0.1}]

left = NIntegrate[I LogZetaDeriv[0.1 + I y], {y, T, 1}]

bot = NIntegrate[LogZetaDeriv[x + I], {x, 0.1, 0.9}]

  N[Re[(right + top + left + bot)/(2 Pi I)]]

Slide $T$ past 14.13, 21.02, 25.01, 30.42: the count goes up by one each time, a whole number out of four integrals. Computers have checked the first ten trillion zeros, and every one stood on the line.
"##;

const LIVING_COMPILER: &str = r##"# The Living Compiler

Two sources send circular waves across a pond. Each picture here is sampled by machine code that was compiled from the formula when this page opened. Move a slider, or drag a number in a formula: the numbers change, the code stays.

## Waves on a pond

k = 3.2 from 1 to 10 step 0.05

d = 2.4 from 0 to 5 step 0.05

phase = 0 from 0 to 6.28 step 0.04

wave(x, y) = Cos[k Sqrt[(x - d)^2 + y^2] - phase] + Cos[k Sqrt[(x + d)^2 + y^2] - phase]

  DensityPlot[wave(x, y), {x, -8, 8}, {y, -5, 5}, PlotPoints -> {640, 400},
    ColorFunction -> {RGBColor["#7FE3FF"], RGBColor["#2A8FC0"], RGBColor["#10202F"], RGBColor["#B07A10"], RGBColor["#FFD866"]}]

## A line through the waves

Along the line through both sources the waves cross and make a standing wave. The third curve adds the harmonics of a plucked string.

pluck(x) = Sin[k x - phase] + Sin[2 k x - phase]/2 + Sin[3 k x - phase]/3

  Plot[{wave(x, 0), wave(x, 3), pluck(x) - 4}, {x, -8, 8}, GridLines -> True, AspectRatio -> 0.42]

## The same waves as a surface

The same function as a surface, from the same source text.

  Plot3D[wave(x, y), {x, -5, 5}, {y, -5, 5}, ColorFunction -> "Ocean", PlotPoints -> 160, BoxRatios -> {1, 1, 0.22}, Mesh -> 0]
"##;

const MISSING_POINT: &str = r##"# The Missing Point

A quotient can equal a sum almost everywhere. This page keeps track of the one place where it does not.

## A hole in a line

a = 1 from -2 to 2 step 0.05

f(x) = (x^2 - a^2)/(x - a)

  Plot[f(x), {x, -3, 3}, GridLines -> True, AspectRatio -> 0.5]

Slide $a$ and watch the hollow point glide along the line: there $f$ has no value. Simplifying keeps that in mind.

  Simplify[(x^2 - b^2)/(x - b)]

## Step by step

Step by step, each line equals the one above it wherever both have a value.

> (x^2 - a^2)/(x - a)
> = (x - a)(x + a)/(x - a) -- a difference of two squares
> = x + a -- cancel the common factor

As a statement about every $x$ it is false, and here is the point that refutes it.

> f(x) == x + a

## Gaps and walls

Some functions have a gap that can be filled, some have a wall.

  Plot[{Sin[4 x]/x, 1/(x - a)}, {x, -3, 3}, PlotRange -> {-4, 5}, GridLines -> True, AspectRatio -> 0.5]

  Limit[Sin[4 x]/x, x -> 0]
"##;

const SURFACES: &str = r##"# Surfaces You Can Hold

Drag to turn, scroll to come closer.

## A knotted tube

A tube winds twice around a ring while it passes three times through it.

r = 0.42 from 0.1 to 0.7 step 0.01

w(u) = 2 + Cos[3 u]

s(u) = Sqrt[4 w(u)^2 + 9]

knot(u, v) = {
    (w(u) + r Cos[v] Cos[3 u]) Cos[2 u] + r Sin[v] (3 Sin[2 u] - 2 w(u) Sin[3 u] Cos[2 u])/s(u),
    (w(u) + r Cos[v] Cos[3 u]) Sin[2 u] - r Sin[v] (3 Cos[2 u] + 2 w(u) Sin[3 u] Sin[2 u])/s(u),
    Sin[3 u] (1 + r Cos[v]) + 2 r Sin[v] w(u) Cos[3 u]/s(u)}

  ParametricPlot3D[knot(u, v), {u, 0, 2 Pi}, {v, 0, 2 Pi}, ColorFunction -> "Twilight", PlotPoints -> {480, 40}, Mesh -> 40]

## The gyroid

Fill space with waves and keep the points where they cancel. What is left cuts all of space into two halves of the same shape, and appears in butterfly wings and printed bones: the gyroid.

  ContourPlot3D[Sin[x] Cos[y] + Sin[y] Cos[z] + Sin[z] Cos[x] == 0, {x, -2 Pi, 2 Pi}, {y, -2 Pi, 2 Pi}, {z, -2 Pi, 2 Pi}, PlotPoints -> 56, ColorFunction -> "Twilight", Mesh -> 0]

## One side, and no pressure

Klein's bottle has one side only: its neck passes through its wall to become the inside.

bottle(u, v) = {
    -2/15 Cos[u] (3 Cos[v] - 30 Sin[u] + 90 Cos[u]^4 Sin[u] - 60 Cos[u]^6 Sin[u] + 5 Cos[u] Cos[v] Sin[u]),
    2/15 (3 + 5 Cos[u] Sin[u]) Sin[v],
    1/15 Sin[u] (3 Cos[v] - 3 Cos[u]^2 Cos[v] - 48 Cos[u]^4 Cos[v] + 48 Cos[u]^6 Cos[v] - 60 Sin[u] + 5 Cos[u] Cos[v] Sin[u] - 5 Cos[u]^3 Cos[v] Sin[u] - 80 Cos[u]^5 Cos[v] Sin[u] + 80 Cos[u]^7 Cos[v] Sin[u])}

A soap film in a bent wire has no pressure on either side. Enneper found this one in 1864.

enneper(u, v) = {u - u^3/3 + u v^2, v - v^3/3 + v u^2, u^2 - v^2}

  GraphicsRow[{
    ParametricPlot3D[bottle(u, v), {u, 0, Pi}, {v, 0, 2 Pi}, ColorFunction -> "Ocean", PlotPoints -> {160, 64}, Mesh -> 16, ViewPoint -> {1.1, -3, 0.5}],
    ParametricPlot3D[enneper(u, v), {u, -2, 2}, {v, -2, 2}, ColorFunction -> "Viridis", PlotPoints -> 90, Mesh -> 18]}]

## A diamond

In a diamond every atom holds four others, at equal angles.

inside(p) = Min[p] >= 0 && Max[p] <= 6

sites = Select[2 Flatten[Table[{i, j, k}, {i, 0, 3}, {j, 0, 3}, {k, 0, 3}], 2], Mod[Total[#], 4] == 0 &]

arms = {{1, 1, 1}, {1, -1, -1}, {-1, 1, -1}, {-1, -1, 1}}

bonds = Select[Flatten[Table[{p, p + q}, {p, sites}, {q, arms}], 1], inside(#[[2]]) &]

  Graphics3D[{RGBColor["#4CC9F0"], Map[Sphere[#, 0.42] &, sites],
    RGBColor["#F7B801"], Map[Sphere[#, 0.34] &, Union[Map[Last, bonds]]],
    RGBColor["#9FB3C8"], Map[Cylinder[#, 0.1] &, bonds]}, Boxed -> False]
"##;

const CHAOS: &str = r##"# Chaotic Dynamics

Lorenz reduced the weather to three numbers and found that it never repeats. Slide $rho$: below 24.7 the path spirals into rest, above it the wings open.

## Two wings

rho = 28 from 10 to 45 step 0.1

flow = NDSolve[{x'[t] == 10 (y[t] - x[t]), y'[t] == x[t] (rho - z[t]) - y[t], z'[t] == x[t] y[t] - 8/3 z[t], x[0] == 1, y[0] == 1, z[0] == 20}, {x, y, z}, {t, 0, 40}][[1]];

path = Table[Evaluate[{x[t], y[t], z[t]} /. flow], {t, 0, 40, 0.0125}];

  Graphics3D[Table[{ColorData["Inferno", 0.25 + 0.75 i/3200], Tube[Take[path, {i + 1, Min[i + 17, 3201]}], 0.16]}, {i, 0, 3184, 16}],
    Boxed -> True, Axes -> True, ViewPoint -> {1.7, -2.2, 0.7}]

## Two paths

Start a second path a hundred thousandth away. For a while nobody can tell them apart; then they have nothing in common.

other = NDSolve[{x'[t] == 10 (y[t] - x[t]), y'[t] == x[t] (rho - z[t]) - y[t], z'[t] == x[t] y[t] - 8/3 z[t], x[0] == 1.00001, y[0] == 1, z[0] == 20}, {x, y, z}, {t, 0, 40}][[1]];

  Plot[Evaluate[{x[t] /. flow, x[t] /. other}], {t, 0, 40}, GridLines -> True, AspectRatio -> 0.36, AxesLabel -> {t, x}]
"##;

const UNITS: &str = r##"# Physical Reality

Quantities carry their units through every step, and exact constants stay exact. Pack the Earth into a black hole and its radius is

  2 G M_earth/c^2 -> mm

A tenth of a volt here, five ohms there: the uncertainty comes along.

  (10 ± 0.1) V/(220 ± 5) ohm -> mA

Scales with a zero of their own, and logarithmic ones:

  100 °C -> °F

  20 dBm -> mW

One gram of anything holds

  1 g c^2 -> TJ

## To the nearest star

b = 0.95 from 0.1 to 0.999 step 0.001

gamma = 1/Sqrt[1 - b^2]

distance = 4.2465 ly

On Earth's clock, and on the traveller's:

  distance/(b c) -> yr

  distance/(b c gamma) -> yr

  Plot[{1/Sqrt[1 - v^2], 1}, {v, 0, 0.995}, GridLines -> True, AspectRatio -> 0.42, AxesLabel -> {"v / c", "gamma"}, PlotStyle -> {RGBColor["#F7B801"], RGBColor["#4CC9F0"]}]

A quantity of the wrong kind is an error with a reason, not a number.

  3 m + 5 s
"##;

const COMPLEX: &str = r##"# Complex Landscapes

Height is the size of a function, colour its angle. Around a zero the colours turn once, around a pole once backwards. This one has three zeros and a pole; drag the pole in the flat picture below.

## Three zeros and a pole

pole = {0, -0.5}

f(z) = (z^3 - 1)/(z - pole[[1]] - pole[[2]] I)

  ComplexPlot3D[f(z), {z, -2 - 2 I, 2 + 2 I}, PlotPoints -> 260, Mesh -> 0, ViewPoint -> {1.4, -2.0, 1.7}]

  Show[ComplexPlot[f(z), {z, -2 - 2 I, 2 + 2 I}], Graphics[Locator["pole", pole]]]

## What flows between

A field of arrows: a source, a sink, and what flows between them.

q = 1 from -1 to 2 step 0.05

field(x, y) = {(x + 1)/((x + 1)^2 + y^2 + 0.05) - q (x - 1)/((x - 1)^2 + y^2 + 0.05), y/((x + 1)^2 + y^2 + 0.05) - q y/((x - 1)^2 + y^2 + 0.05)}

  GraphicsGrid[{{VectorPlot[field(x, y), {x, -2, 2}, {y, -2, 2}, PlotPoints -> 21, ColorFunction -> "Viridis", PlotLabel -> "source and sink"], ComplexPlot[Sin[z], {z, -4 - 4 I, 4 + 4 I}, PlotLabel -> Sin[z]]},
    {ComplexPlot[z^5 - 1, {z, -1.6 - 1.6 I, 1.6 + 1.6 I}, PlotLabel -> z^5 - 1], ComplexPlot[Exp[1/z], {z, -0.6 - 0.6 I, 0.6 + 0.6 I}, PlotLabel -> Exp[1/z]]}}]
"##;

const RULES: &str = r##"# Rules and Networks

A cell looks at itself and its two neighbours, and a number below 256 says what it becomes. Rule 30 makes noise from one black cell. Slide the number and see the other rules.

rule = 30 from 0 to 255 step 1

n = 120 from 8 to 240 step 4

cells(states, dark, light) = Graphics[Raster[Reverse[states], {{0, 0}, {Length[First[states]], Length[states]}}, {0, 1}, {RGBColor[dark], RGBColor[light]}]]

  cells(CellularAutomaton[rule, {{1}, 0}, n], "#10202F", "#7FE3FF")

Rule 110 only ever grows to the left. Among its triangles run lines that meet, stop or pass through each other, and out of such meetings one can build a computer.

  cells(Map[Take[#, 2 n + 1] &, CellularAutomaton[110, {{1}, 0}, 2 n]], "#1E1720", "#FFD866")

## Space out of nothing

Here is a rule for relations instead of cells: wherever two of them share their first element, $\{x, y\}$ and $\{x, z\}$, four take their place and bring one new element $w$. No distance, no direction, no space: only what is connected to what.

steps = 9 from 1 to 13 step 1

state = HypergraphEvolve[{{x, y}, {x, z}} -> {{x, z}, {x, w}, {y, w}, {z, w}}, {{1, 1}, {1, 1}}, steps, "FinalState"];

  GraphPlot3D[HypergraphEdges[state]]

  Length[state]

A sheet crumples itself out of the rule. Is it one? Walk $r$ steps from an element and count how many you can reach: on a line about $r$, on a sheet $r^2$, in space $r^3$. The power is the dimension, and nobody had to say what space is.

big = HypergraphEvolve[{{x, y}, {x, z}} -> {{x, z}, {x, w}, {y, w}, {z, w}}, {{1, 1}, {1, 1}}, 14, "FinalState"];

  Table[HypergraphDimension[big, r], {r, 1, 6}]

## A sphere by rewriting

Each triangle gives way to three, whose new corners rise to the sphere.

generation = 3 from 0 to 4 step 1

mid(a, b) = 2 (a + b)/Sqrt[Total[(a + b)^2]]

split(net) = net /. tri[a_, b_, c_] :> {tri[a, mid(a, b), mid(c, a)], tri[b, mid(b, c), mid(a, b)], tri[c, mid(c, a), mid(b, c)]}

seed = Flatten[Table[tri[{2 i, 0, 0}, {0, 2 j, 0}, {0, 0, 2 h}], {i, {-1, 1}}, {j, {-1, 1}}, {h, {-1, 1}}]]

net = Flatten[Nest[split, N[seed], generation]];

edges = Union[Flatten[net /. tri[a_, b_, c_] :> {Sort[{a, b}], Sort[{b, c}], Sort[{c, a}]}, 1]];

  Graphics3D[{RGBColor["#5B7C99"], Map[Cylinder[#, 0.05/(1 + generation)] &, edges],
    Map[{ColorData["Inferno", 0.45 + 0.13 (#[[3]] + 2)], Sphere[#, 0.17/(1 + generation)]} &, Union[Flatten[edges, 1]]]}, Boxed -> False]
"##;

const DRAWING: &str = r##"# Drawing with Mathematics

A picture is an expression. It is made by formulas, and rules rewrite it like any other.

## A rose and a mandala

petals = 7 from 2 to 13 step 1

turns = 4 from 1 to 9 step 1

rose = Line[Table[Cos[petals t/turns] {Cos[t], Sin[t]}, {t, 0, 2 Pi turns, Pi/180}]];

ring(m) = Table[Module[{c = Cos[2 Pi i/m], s = Sin[2 Pi i/m]}, {Hue[i/m, 0.65, 1], BezierCurve[Map[{c #[[1]] - s #[[2]], s #[[1]] + c #[[2]]} &, {{0.12, 0}, {0.9, 0.75}, {1.25, -0.2}, {0.55, -0.62}}]]}], {i, 0, m - 1}]

mandala = Graphics[{Thickness[0.004], N[ring(24)]}]

  GraphicsRow[{Graphics[{RGBColor["#4CC9F0"], Thickness[0.004], N[rose]}], mandala}]

## One rule for every petal

One rule turns every curve of the mandala into a glass petal.

  mandala /. BezierCurve[p_] :> {Opacity[0.22], EdgeForm[White], Polygon[p]}

## Three corners, one circle

Drag the corners. The circle through them follows, and so does its radius.

A = {-1.6, -0.9}

B = {1.8, -0.6}

C0 = {0.3, 1.5}

center = Module[{p = B - A, q = C0 - A}, A + {q[[2]] Total[p^2] - p[[2]] Total[q^2], p[[1]] Total[q^2] - q[[1]] Total[p^2]}/(2 (p[[1]] q[[2]] - p[[2]] q[[1]]))]

radius = Sqrt[Total[(A - center)^2]]

  Graphics[{RGBColor["#F7B801"], Thickness[0.005], Circle[center, radius], Point[center],
    RGBColor["#4CC9F0"], Opacity[0.18], Polygon[{A, B, C0}], Opacity[1], Line[{A, B, C0, A}],
    Locator["A", A], Locator["B", B], Locator["C0", C0]}, PlotRange -> {{-4, 4}, {-2.6, 2.8}}, Axes -> True, GridLines -> True]
"##;

const CALCULUS: &str = r##"# Calculus and Series

Exact answers first, then the sums that come close to them.

## Exact answers

  D[x^2 Sin[x], x]

  Integrate[x^2 Exp[-x], {x, 0, Infinity}]

  Integrate[1/(1 + x^2), x]

  Limit[(1 + 1/n)^n, n -> Infinity]

  Normal[Series[Exp[x] Cos[x], {x, 0, 5}]]

> D[Sin[x]^2, x] == 2 Sin[x] Cos[x]

## One point, farther and farther

A Taylor polynomial knows a function at one point only, and yet each term carries it further out.

order = 5 from 0 to 14 step 1

sine(x) = Sum[(-1)^j x^(2 j + 1)/(2 j + 1)!, {j, 0, order}]

cosine(x) = Sum[(-1)^j x^(2 j)/(2 j)!, {j, 0, order}]

  Plot[{Sin[x], sine(x)}, {x, -14, 14}, PlotRange -> {-2.2, 2.2}, GridLines -> True, AspectRatio -> 0.4]

  Plot[{Cos[x], cosine(x)}, {x, -14, 14}, PlotRange -> {-2.2, 2.2}, GridLines -> True, AspectRatio -> 0.4, PlotStyle -> {RGBColor["#2FA77C"], RGBColor["#C94A7A"]}]

## Phase space

A pendulum, drawn as angle against speed. Around the middle it swings; far out it goes over the top.

damping = 0.15 from 0 to 1 step 0.01

  VectorPlot[{v, -Sin[x] - damping v}, {x, -7, 7}, {v, -4, 4}, PlotPoints -> {31, 19}, ColorFunction -> "Inferno", AspectRatio -> 0.57]
"##;

const WORLD: &str = r##"# World, Sound and Score

The shortest way from Amsterdam to Tokyo passes over the north of Siberia. On a flat map a great circle bends.

amsterdam = {52.31, 4.76}

tokyo = {35.55, 139.78}

sanfrancisco = {37.62, -122.38}

  GeoGraphics[{RGBColor["#F7B801"], Thickness[0.004], GeoPath[{amsterdam, tokyo}], RGBColor["#4CC9F0"], GeoPath[{tokyo, sanfrancisco}], RGBColor["#EF476F"], GeoPath[{sanfrancisco, amsterdam}],
    GeoMarker[amsterdam, "Amsterdam"], GeoMarker[tokyo, "Tokyo"], GeoMarker[sanfrancisco, "San Francisco"]}, GeoRange -> {{-58, -180}, {80, 180}}]

way(p, q) = 2 * 6371.0 km ArcSin[Sqrt[Sin[(p[[1]] - q[[1]]) Pi/360]^2 + Cos[p[[1]] Pi/180] Cos[q[[1]] Pi/180] Sin[(p[[2]] - q[[2]]) Pi/360]^2]]

legs = N[{way(amsterdam, tokyo), way(tokyo, sanfrancisco), way(sanfrancisco, amsterdam)}]

  Total[legs]/(900 km/h) -> h

## A string and its overtones

decay = 5 from 1 to 12 step 0.1

tone(t) = Exp[-decay t] (Sin[880 Pi t] + Sin[1760 Pi t]/2 + Sin[2640 Pi t]/3 + Sin[3520 Pi t]/4)

  Audio[{Table[0.5 tone(t), {t, 0, 0.6, 1/8000}]}, SampleRate -> 8000]

  Audio[{Table[0.4 Sin[2 Pi (200 t + 1500 t^2)] + 0.3 Sin[2 Pi (3000 t - 1100 t^2)], {t, 0, 1, 1/8000}]}, SampleRate -> 8000, View -> "Spectrogram"]

## Numbers that sing

Fibonacci's numbers, seven at a time, on a major scale.

fib = Nest[Append[#, #[[-1]] + #[[-2]]] &, {1, 1}, 22]

scale = {0, 2, 4, 5, 7, 9, 11, 12}

  Sound[Map[SoundNote[scale[[Mod[#, 8] + 1]], If[EvenQ[#], 1, 1/2]] &, fib], Tempo -> 108]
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
                        let drawn = ["Plot", "Graphics", "Audio[", "Sound[", "Show["].iter().any(|h| matches!(b.kind, BlockKind::Equation(_)) && b.text.contains(h));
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
