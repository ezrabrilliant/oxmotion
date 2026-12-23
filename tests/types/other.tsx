import { Box } from "oxmotion";

export type Size = { width: number };
export const Card = ({ size }: { size: Size }) => <Box style={size} />;
