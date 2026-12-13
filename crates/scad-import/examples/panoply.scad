// A small panoply of the supported subset, used as a manual smoke test and a
// fixture: modules, functions, for, list comprehensions, cone, mirror, and an
// axis-angle rotate.

module peg(h, r, r2) {
    cylinder(h = h, r1 = r, r2 = r2);
}

function ring_radius(i, n) = 8 + 2 * sin(i * 360 / n);

$fn = 0; // faceting is deferred (ADR §Facets); the importer ignores it.

difference() {
    sphere(r = 12);

    for (i = [0:3]) {
        rotate(a = i * 90, v = [0, 0, 1])
            translate([ring_radius(i, 4), 0, 0])
            peg(h = 30, r = 2, r2 = 0);
    }
}
