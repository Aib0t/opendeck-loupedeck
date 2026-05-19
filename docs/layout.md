# Loupedeck OpenDeck layout

## Loupedeck Live physical device layout

```text
[3 knobs] | left strip | [3 x 4 matrix] | right strip | [3 knobs]
------------------------------------------------------------------
[8 physical buttons below the screen]
```

## OpenDeck Grid

The plugin registers the device as a 6 x 5 OpenDeck grid.

Rows 0-2 are drawable screen regions. Rows 3-4 expose the lower hardware
buttons and unused logical slots. Only positions 0-17 accept images.

| OpenDeck Pos | Column | Row | Physical Region      | Pixel X Range | Pixel Y Range |
|-------------:|-------:|----:|----------------------|---------------|---------------|
| 0            | 0      | 0   | Left strip, top      | 0..60         | 0..90         |
| 1            | 1      | 0   | Matrix col 0, row 0  | 60..150       | 0..90         |
| 2            | 2      | 0   | Matrix col 1, row 0  | 150..240      | 0..90         |
| 3            | 3      | 0   | Matrix col 2, row 0  | 240..330      | 0..90         |
| 4            | 4      | 0   | Matrix col 3, row 0  | 330..420      | 0..90         |
| 5            | 5      | 0   | Right strip, top     | 420..480      | 0..90         |
| 6            | 0      | 1   | Left strip, middle   | 0..60         | 90..180       |
| 7            | 1      | 1   | Matrix col 0, row 1  | 60..150       | 90..180       |
| 8            | 2      | 1   | Matrix col 1, row 1  | 150..240      | 90..180       |
| 9            | 3      | 1   | Matrix col 2, row 1  | 240..330      | 90..180       |
| 10           | 4      | 1   | Matrix col 3, row 1  | 330..420      | 90..180       |
| 11           | 5      | 1   | Right strip, middle  | 420..480      | 90..180       |
| 12           | 0      | 2   | Left strip, bottom   | 0..60         | 180..270      |
| 13           | 1      | 2   | Matrix col 0, row 2  | 60..150       | 180..270      |
| 14           | 2      | 2   | Matrix col 1, row 2  | 150..240      | 180..270      |
| 15           | 3      | 2   | Matrix col 2, row 2  | 240..330      | 180..270      |
| 16           | 4      | 2   | Matrix col 3, row 2  | 330..420      | 180..270      |
| 17           | 5      | 2   | Right strip, bottom  | 420..480      | 180..270      |

## Encoders

The six knobs are exposed through OpenDeck's encoder API.

| OpenDeck Encoder | Physical Location   | Normalized Raw ID |
|-----------------:|---------------------|------------------:|
| 0                | Left knob, top      | 0                 |
| 1                | Left knob, middle   | 1                 |
| 2                | Left knob, bottom   | 2                 |
| 3                | Right knob, top     | 3                 |
| 4                | Right knob, middle  | 4                 |
| 5                | Right knob, bottom  | 5                 |

## Lower Buttons

The lower row buttons are exposed as OpenDeck key positions 18-25.

| OpenDeck Pos | Raw Button Code | Description |
|-------------:|----------------:|-------------|
| 18           | 0x07            | Home        |
| 19           | 0x08            | Circle 1    |
| 20           | 0x09            | Circle 2    |
| 21           | 0x0a            | Circle 3    |
| 22           | 0x0b            | Circle 4    |
| 23           | 0x0c            | Circle 5    |
| 24           | 0x0d            | Circle 6    |
| 25           | 0x0e            | Circle 7    |

## Screen Dimensions

- Total screen width: 480px
- Total screen height: 270px
- Side strips: 60px wide
- Matrix keys: 90px x 90px
- Matrix starts at x=60
- Right strip starts at x=420
