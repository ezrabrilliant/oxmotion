import { Box, Text, useVideoConfig } from "oxmotion";

export function Card() {
  const { id, width, height, fps, durationInFrames } = useVideoConfig();
  return (
    <Box style={{ width: "100%", height: "100%" }}>
      <Text>{`${id} ${width}x${height} @${fps}fps, ${durationInFrames} frames`}</Text>
    </Box>
  );
}
