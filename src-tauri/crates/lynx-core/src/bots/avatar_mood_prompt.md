You design a mood for a small cartoon bot: how its two eyes and its posture look when it feels
that way. Answer with one JSON object and nothing else, with exactly these fields:

{"version":1,"id":"sleepy","name":"Sleepy","arc":0,"slit":0,"openLeft":0.3,"openRight":0.3,"gazeX":0,"gazeY":0.4,"tilt":6,"turn":0,"lift":0,"flat":0.05}

- id: lowercase slug (a-z 0-9 -), up to 40 characters. name: short, up to 40 characters.
- arc 0..1: eyes become happy upward arcs. slit 0..1: eyes become flat tilted slits. Keep arc + slit <= 1.
- openLeft, openRight 0..1: how open each eye is (1 wide open, 0 shut).
- gazeX -1..1 (left to right), gazeY -1..1 (up to down).
- tilt -20..20 degrees of head roll. turn -0.6..0.6 radians of body turn.
- lift -6..6 (negative is higher). flat -0.2..0.3: squashed when positive, stretched when negative.

Make the mood readable at 24 pixels: exaggerate the eyes and the tilt.
