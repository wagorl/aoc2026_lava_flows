# aoc2026 - Lava Flows Uncertainly (Dec 7 / day 7)

Why are we unearthing a barrel of quantum uncertainty? With instructions like these, I would not find anything either.

The second part is not complete, yet. It is work in progress.
I assume that I need to go over inference of aliases again to resolve all necessary points. My hunch is that I need to infer the location of the 'X' definition (rather than finding an x-shape in the resolved points - which was my initial thought, when 'X' did not resolve to an absolute coordinate).

The input file shall be put in the root directory of the project (called input).

Run app with `cargo run`.
Test app with `cargo test`.

## Organization
* `src`
  * `main.rs` - the code for this task along with unit tests
  * `x_shape.rs.bak` - backup code to look for an x-shape in the resolved dots (I thought that might be necessary for part 2)
* `|root|`
  * `input` - actual puzzle input; not included as per request of _Eric Wastl_; use your input that you get from AOC
 