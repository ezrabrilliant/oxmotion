import { loadFont, staticFile } from "oxmotion";

/** For headlines. All other text is in Inter, which is built in. */
export const serif = "Instrument Serif";

loadFont({ family: serif, src: staticFile("fonts/InstrumentSerif-Regular.ttf") });
