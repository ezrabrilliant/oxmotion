import { Box, Composition, Fill } from "oxmotion";

// The icon of the preview window: an "o" with something that moves around it.
// oxmotion makes it: `oxmotion still Icon -o icon.png`
function Icon() {
  return (
    <Fill
      style={{
        background: "linear-gradient(160deg, #fb923c, #c2410c)",
        borderRadius: 56,
        alignItems: "center",
        justifyContent: "center",
      }}
    >
      <Box style={{ width: 172, height: 172, borderRadius: 86, border: "34px solid white" }} />
      <Fill style={{ transform: "rotate(45deg)", alignItems: "center" }}>
        <Box style={{ marginTop: 17, padding: 12, borderRadius: 42, background: "#e8641f" }}>
          <Box style={{ width: 60, height: 60, borderRadius: 30, background: "white" }} />
        </Box>
      </Fill>
    </Fill>
  );
}

export default <Composition id="Icon" component={Icon} width={256} height={256} fps={30} durationInFrames={1} />;
