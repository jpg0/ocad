// A 20 mm cube with a 5 mm through hole, in the raw OpenSCAD frame.
// The importer should recover the same solid as the DSL fixture
// (engine/examples/cube-minus-cylinder.ml): ~6429 mm³.

difference() {
    translate([-10, -10, -10]) cube(20, center = false);
    cylinder(h = 40, r = 5, center = true);
}
