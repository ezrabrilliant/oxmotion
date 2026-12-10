import { Box, Text, useCurrentFrame } from "oxmotion";

export function Badge({ label }: { label: string }) {
  const local = useCurrentFrame();
  return (
    <Box style={{ padding: "12px 24px", borderRadius: 999, opacity: local / 10 }}>
      <Text style={{ fontSize: 32 }}>{label} @ {local}</Text>
    </Box>
  );
}
