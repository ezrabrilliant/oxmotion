# Examples

Four videos in one project. With `oxmotion` [installed](../README.md#try-it), run this in here to see all of them:

```sh
oxmotion preview
```

`oxmotion render Chart` makes one of them, as `out/Chart.mp4`.

| | |
|---|---|
| <img src="pictures/Chart.png" width="420" alt="A rising red line on paper: carbon dioxide in the air, 427.4 parts per million in 2025, 35% more than in 1959"> | **Chart** [(code)](src/Chart.tsx)<br>A line that draws itself, from the numbers in [a JSON file](src/co2.json). Its label counts along. Shows `interpolate` with many steps, `<Path>` and a font of its own. |
| <img src="pictures/Captions.png" width="180" alt="Large white words on blue: and the time when each one starts"> | **Captions** [(code)](src/Captions.tsx)<br>Words that come up when they are said, for a vertical video. [The words and their times](src/captions.json) are in the form in which speech recognition returns them. Shows `fitText`, which makes each line as large as fits, and `spring`. |
| <img src="pictures/Logo.png" width="420" alt="The head of an ox, drawn with a thick line, and orange sparks around it"> | **Logo** [(code)](src/Logo.tsx)<br>A drawing that draws itself, with sparks and sounds. Shows `strokeDashoffset`, `<Audio>`, `<Sequence>` and `random`. |
| <img src="../docs/examples.webp" width="420" alt="The other three videos next to each other, and the words: Made of code"> | **Showcase** [(code)](src/Showcase.tsx)<br>Plays the other three as video files, with music. Shows `<Video>` and a volume that changes. |

The data of the chart is from the [NOAA Global Monitoring Laboratory](https://gml.noaa.gov/ccgg/trends/) and, until April 1974, from C. David Keeling of the Scripps Institution of Oceanography. The font Instrument Serif has the [SIL Open Font License 1.1](public/fonts/OFL.txt). The sounds were made for this project.
