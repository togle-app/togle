// Tests look at what is on the screen, not at how it got there: with no movement a page that is closed is gone at
// once, the way it is on a phone set to "Remove animations". The tests of the movement itself switch it back on.
require('./src/motion').motion.still = true;
