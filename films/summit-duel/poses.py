"""Pose library for the summit duel.

A pose maps VRM humanoid bones to Euler degrees [y, x, z] about the model's own axes at that joint (the
character faces +z, its left is +x, up is +y), as `kalaa animate` reads them. Conventions that hold for
every VRM:

- right arm (points -x in the T-pose): +z lowers it, -z raises it, +y swings it forward.
- left arm: mirror (+z raises, -z lowers, -y swings forward).
- forearms: +y bends the right elbow forward, -y the left.
- legs: -x lifts a thigh forward, +x swings it back; +x on a shin bends the knee.
- spine / chest / neck / head: +x leans forward, +y turns to the character's left.

`root` is extra: [dx, dy, dz] metres added to the object's position (hip drop for a crouch).
"""

ARMS_DOWN = {"leftUpperArm": [0, 0, -75], "rightUpperArm": [0, 0, 75],
             "leftLowerArm": [-10, 0, 0], "rightLowerArm": [10, 0, 0]}


def fist(side, amount=1.0):
    """Curl a hand's fingers round a grip."""
    s = 1 if side == "right" else -1
    out = {}
    for f in ["Index", "Middle", "Ring", "Little"]:
        out[f"{side}{f}Proximal"] = [0, 0, s * 75 * amount]
        out[f"{side}{f}Intermediate"] = [0, 0, s * 90 * amount]
        out[f"{side}{f}Distal"] = [0, 0, s * 55 * amount]
    out[f"{side}ThumbProximal"] = [s * 30 * amount, 0, s * 20 * amount]
    out[f"{side}ThumbDistal"] = [0, 0, s * 30 * amount]
    return out


def pose(*parts):
    out = {}
    for p in parts:
        out.update(p)
    return out


POSES = {
    # Standing, weight on both feet, sword low at the right side.
    "idle": pose(ARMS_DOWN, fist("right"), {
        "rightUpperArm": [10, 0, 72], "rightLowerArm": [30, 0, 0], "rightHand": [0, 0, -10],
        "spine": [0, 2, 0], "head": [0, 4, 0],
        "leftUpperLeg": [0, 0, 4], "rightUpperLeg": [0, 0, -4],
    }),
    # Side-on fencing guard, right foot forward, sword reaching at the opponent.
    "guard": pose(fist("right"), {
        "hips": [28, 0, 0], "spine": [-8, 6, 0], "chest": [-8, 4, 0], "neck": [-6, 0, 0], "head": [-8, 4, 0],
        "rightUpperArm": [70, 0, 45], "rightLowerArm": [35, 0, 0], "rightHand": [0, 0, -25],
        "leftUpperArm": [30, 0, -55], "leftLowerArm": [-40, 0, 0],
        "rightUpperLeg": [-5, -30, -6], "rightLowerLeg": [0, 35, 0], "rightFoot": [0, -8, 0],
        "leftUpperLeg": [-30, 22, 10], "leftLowerLeg": [0, 30, 0], "leftFoot": [0, -12, 0],
        "root": [0, -0.08, 0],
    }),
    # Sword raised over the right shoulder, body coiled.
    "windup": pose(fist("right"), {
        "hips": [40, 4, 0], "spine": [-14, -4, 0], "chest": [-12, -6, 0], "head": [-14, 6, 0],
        "rightUpperArm": [30, 0, -60], "rightLowerArm": [70, 0, 0], "rightHand": [0, -30, 0],
        "leftUpperArm": [-40, 0, -40], "leftLowerArm": [-30, 0, 0],
        "rightUpperLeg": [0, -20, -8], "rightLowerLeg": [0, 30, 0],
        "leftUpperLeg": [-20, 25, 10], "leftLowerLeg": [0, 45, 0], "leftFoot": [0, -15, 0],
        "root": [0, -0.12, 0],
    }),
    # The cut: the sword has swept down and across, the body lunges.
    "slash": pose(fist("right"), {
        "hips": [-10, 14, 0], "spine": [10, 12, 0], "chest": [12, 10, 0], "head": [10, -12, 0],
        "rightUpperArm": [95, 0, 30], "rightLowerArm": [10, 0, 0], "rightHand": [0, 20, -10],
        "leftUpperArm": [-10, 0, -70], "leftLowerArm": [-20, 0, 0],
        "rightUpperLeg": [-10, -55, -6], "rightLowerLeg": [0, 60, 0], "rightFoot": [0, 10, 0],
        "leftUpperLeg": [-15, 35, 8], "leftLowerLeg": [0, 25, 0], "leftFoot": [0, -20, 0],
        "root": [0, -0.22, 0.15],
    }),
    # A straight lunge with the point.
    "thrust": pose(fist("right"), {
        "hips": [50, 10, 0], "spine": [-10, 8, 0], "chest": [-10, 6, 0], "head": [-25, 0, 0],
        "rightUpperArm": [95, 0, -5], "rightLowerArm": [0, 0, 0], "rightHand": [0, -10, 0],
        "leftUpperArm": [-20, 0, -20], "leftLowerArm": [0, 0, 0],
        "rightUpperLeg": [-20, -65, -6], "rightLowerLeg": [0, 60, 0],
        "leftUpperLeg": [-30, 40, 12], "leftLowerLeg": [0, 10, 0], "leftFoot": [0, -25, 0],
        "root": [0, -0.25, 0.25],
    }),
    # Sword held across, high, taking a blow.
    "block": pose(fist("right"), {
        "hips": [20, -6, 0], "spine": [0, -8, 0], "chest": [0, -6, 0], "head": [0, 8, 0],
        "rightUpperArm": [60, 0, -25], "rightLowerArm": [80, 0, 0], "rightHand": [-60, 0, -40],
        "leftUpperArm": [-50, 0, -20], "leftLowerArm": [-70, 0, 0],
        "rightUpperLeg": [-5, -10, -8], "rightLowerLeg": [0, 30, 0],
        "leftUpperLeg": [-10, 25, 10], "leftLowerLeg": [0, 40, 0], "leftFoot": [0, -15, 0],
        "root": [0, -0.12, -0.05],
    }),
    # Running dash, leaning hard, sword trailing.
    "dash": pose(fist("right"), {
        "hips": [10, 25, 0], "spine": [0, 15, 0], "chest": [0, 10, 0], "head": [0, -25, 0],
        "rightUpperArm": [-50, 0, 55], "rightLowerArm": [20, 0, 0], "rightHand": [0, 30, 0],
        "leftUpperArm": [-40, 0, -60], "leftLowerArm": [-60, 0, 0],
        "rightUpperLeg": [0, -70, 0], "rightLowerLeg": [0, 80, 0],
        "leftUpperLeg": [0, 40, 0], "leftLowerLeg": [0, 60, 0], "leftFoot": [0, 20, 0],
        "root": [0, -0.1, 0],
    }),
    # Struck: thrown back, head snapping.
    "hit": pose(fist("right", 0.6), {
        "hips": [-10, -15, 0], "spine": [0, -15, 0], "chest": [0, -12, 0], "neck": [0, -10, 0], "head": [10, -20, 0],
        "rightUpperArm": [-20, 0, 30], "rightLowerArm": [30, 0, 0],
        "leftUpperArm": [20, 0, -30], "leftLowerArm": [-40, 0, 0],
        "rightUpperLeg": [0, -30, -10], "rightLowerLeg": [0, 20, 0],
        "leftUpperLeg": [0, 10, 12], "leftLowerLeg": [0, 50, 0],
        "root": [0, -0.06, -0.1],
    }),
    # Down on one knee, sword planted, head bowed.
    "kneel": pose(fist("right"), {
        "hips": [10, 10, 0], "spine": [0, 15, 0], "chest": [0, 10, 0], "head": [0, 25, 0],
        "rightUpperArm": [60, 0, 60], "rightLowerArm": [40, 0, 0], "rightHand": [0, 40, 0],
        "leftUpperArm": [-20, 0, -60], "leftLowerArm": [-50, 0, 0],
        "rightUpperLeg": [0, -85, -5], "rightLowerLeg": [0, 85, 0], "rightFoot": [0, 0, 0],
        "leftUpperLeg": [0, 10, 5], "leftLowerLeg": [0, 100, 0], "leftFoot": [0, 40, 0],
        "root": [0, -0.42, 0],
    }),
    # Airborne leap, knees tucked, sword high behind.
    "leap": pose(fist("right"), {
        "hips": [0, 20, 0], "spine": [0, -10, 0], "chest": [0, -10, 0], "head": [0, 10, 0],
        "rightUpperArm": [20, 0, -70], "rightLowerArm": [60, 0, 0],
        "leftUpperArm": [0, 0, -10], "leftLowerArm": [-30, 0, 0],
        "rightUpperLeg": [0, -80, 0], "rightLowerLeg": [0, 110, 0],
        "leftUpperLeg": [0, -30, 0], "leftLowerLeg": [0, 100, 0],
    }),
    # Sword pointed at the opponent, arm straight: a challenge.
    "point": pose(fist("right"), {
        "hips": [20, 0, 0], "spine": [-5, 0, 0], "chest": [-10, 0, 0], "head": [-20, 0, 0],
        "rightUpperArm": [85, 0, 5], "rightLowerArm": [0, 0, 0], "rightHand": [0, 0, 0],
        "leftUpperArm": [0, 0, -72], "leftLowerArm": [-10, 0, 0],
        "leftUpperLeg": [0, 0, 6], "rightUpperLeg": [0, 0, -6],
    }),
}

# Seed's mech arm (by node name, Kalaa's [x, y, z]): curled over her head, or striking forward.
MECH = {
    "rest": {},
    "raised": {"robo_upper_arm.L": [0, 0, 50], "robo_forearm.L": [0, 0, 60]},
    "strike": {"robo_upper_arm.L": [0, 0, 110], "robo_forearm.L": [0, 0, 15]},
}


def mirror(p):
    """Swap left and right (y and z flip sign)."""
    out = {}
    for k, v in p.items():
        if k == "root":
            out[k] = [-v[0], v[1], v[2]]
            continue
        k2 = k.replace("left", "@").replace("right", "left").replace("@", "right")
        out[k2] = [-v[0], v[1], -v[2]]
    return out


def to_kalaa(p):
    """Poses here are written [y, x, z]; Kalaa's JSON takes [x, y, z] (and applies y, then x, then z)."""
    return {k: [v[1], v[0], v[2]] for k, v in p.items() if k != "root"}
