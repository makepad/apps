//! The behaviors that the facility comes with, each a whole script to read, change and train.

/// A name and its script.
pub type Preset = (&'static str, &'static str);

pub const PRESETS: [Preset; 6] = [
    ("Hop & Stick", "\
# Crouch, push off with legs and toes, and stick the landing.
param depth = 0.018 [0.005..0.032]
param dip = 14 [6..30]
param hold = 3 [1..15]
param push = 0.50 [0.10..1.00]
param lean = 0.00 [-0.35..0.35]
param pose = 0.00 [-0.30..0.30]
param catch = 1.30 [0.60..2.00]

reward height = 6.0
reward air_time = 3.0
reward stability = 2.5
reward smoothness = 0.5
penalty fall = 10.0

yield crouch(depth, dip, 1.2)
yield lean(0, pose, hold)
yield hop(push, lean, 0, 16)
while duck.feet_down() == 0 {
    yield balance(1, catch)
}
yield balance(40, catch)
"),
    ("360 Spin Hop", "\
# Wind up, pop round, catch it, and go again until he has turned all the way.
param twist = 0.35 [0.15..0.70]
param pop = 0.50 [0.00..1.00]
param beat = 14 [9..22]
param settle = 4 [1..8]
param catch = 1.00 [0.50..2.00]

reward yaw_deg = 0.05
reward stability = 2.5
reward smoothness = 0.5
penalty fall = 10.0

for i in 0..30 {
    if duck.yaw() > 2 * pi {
        break
    }
    yield spin(twist, pop, beat)
    yield balance(settle, catch)
}
yield balance(30, catch)
"),
    ("Heel Manual", "\
# Rock back until only the heels touch, hold it there, and come down softly.
param rock = -0.08 [-0.25..0.05]
param windup = 10 [4..24]
param toes_up = -0.25 [-0.45..-0.08]
param pitch_kp = 0.50 [0.00..2.50]
param ankle_kd = 0.05 [0.00..0.30]
param down = 1.00 [0.50..2.00]

reward manual_hold = 4.0
reward stability = 2.5
reward smoothness = 0.5
penalty fall = 10.0

yield lean(0, rock, windup)
for i in 0..20 {
    yield manual(toes_up, 5, pitch_kp, ankle_kd)
    if duck.tilt() > 0.45 {
        break
    }
}
yield balance(50, down)
"),
    ("One-Foot Flamingo", "\
# Throw the weight over the left foot, lift the right one, and set it down again.
param sway = 0.10 [-0.10..0.35]
param swing = 8 [3..24]
param shift = 0.30 [0.05..0.50]
param lift = 0.025 [0.012..0.045]
param hold = 20 [8..60]
param down = 1.00 [0.50..2.00]

reward one_foot_hold = 8.0
reward stability = 2.5
reward smoothness = 0.5
penalty fall = 10.0

yield lean(sway, 0, swing)
yield one_foot(1, lift, shift, hold)
yield balance(50, down)
"),
    ("Victory Bow", "\
# A deep bow with a flourish of the head, and up again.
param depth = 0.30 [0.10..0.60]
param nod = 0.25 [0.10..0.45]
param down = 32 [24..60]
param look = 0.45 [0.30..0.80]
param beat = 14 [11..24]
param up = 34 [26..60]

reward lean_deg = 0.15
reward stability = 2.5
reward smoothness = 1.5
penalty fall = 10.0

yield bow(depth, nod, down)
for i in 0..2 {
    yield head(nod, nod, look, 0, beat)
    yield head(nod, nod, -look, 0, beat)
}
yield bow(0, 0, up)
yield balance(20, 1.0)
"),
    ("Happy Bounce", "\
# Bob up and down on the beat, the head along with it.
param amp = 0.010 [0.003..0.024]
param freq = 1.40 [0.80..2.20]
param bars = 50 [30..90]
param ease = 14 [6..30]
param firm = 1.00 [0.50..1.80]

reward bounce = 0.15
reward stability = 2.5
reward smoothness = 1.0
penalty fall = 10.0

for i in 0..3 {
    yield dance(amp, freq, bars)
    yield crouch(amp / 2, ease, firm)
}
yield balance(30, firm)
"),
];

/// What a new behavior begins with.
pub const NEW: &str = "\
# What he does, line by line. The trainer turns each `param` inside its range.
param depth = 0.012 [0.005..0.030]
param down = 20 [8..40]
param up = 20 [8..40]

# What a good try is worth.
reward bounce = 1.0
reward stability = 2.5
reward smoothness = 0.5
penalty fall = 10.0

for i in 0..2 {
    yield crouch(depth, down, 1.0)
    yield balance(up, 1.0)
}
";
