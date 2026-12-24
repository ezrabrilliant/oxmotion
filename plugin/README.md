# oxmotion for coding agents

Tell Claude Code what video you want, and it writes it, renders it, looks at it and improves it. This plugin teaches it how to do that with [oxmotion](https://github.com/ezrabrilliant/oxmotion).

You need [oxmotion itself](https://github.com/ezrabrilliant/oxmotion#try-it) and FFmpeg. Then, in a terminal:

```sh
claude plugin marketplace add ezrabrilliant/oxmotion
claude plugin install oxmotion@oxmotion
```

In a new session, ask for a video:

> Make a promo of 12 seconds for my coffee shop, for Instagram. We open on Saturday, 9 January.

Claude picks the skill that fits. You can also name one:

| Skill | For |
|---|---|
| `/oxmotion:make-video` | Any video or animation, new or not |
| `/oxmotion:videos-from-data` | Animated charts, and one video for each row of a table |
| `/oxmotion:caption-video` | Captions for a clip in which somebody talks. It needs a program for speech recognition, such as [Whisper](https://github.com/openai/whisper) |
| `/oxmotion:port-from-remotion` | Moving a Remotion project to oxmotion, and comparing both videos frame by frame |

`claude plugin update oxmotion@oxmotion` gets the newest version of the skills. The plugin and oxmotion have the same version numbers, so update both together: the command that installs oxmotion also updates it. The [changelog](https://github.com/ezrabrilliant/oxmotion/blob/main/CHANGELOG.md) says what is new.

## Other agents

The skills are in the open format of [agentskills.io](https://agentskills.io), which many agents can read. This installs them for the one that you use:

```sh
npx skills add ezrabrilliant/oxmotion
```

## What the plugin can do on your computer

It contains only text: no program, no hook and no server. The commands in it, such as `oxmotion render`, run only if you or your settings allow them.

## License

MIT or Apache-2.0, at your option.
