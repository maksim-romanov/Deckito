# Dataset

YouTube clips for local experiments only (not tracked in git, `data/` is in `.gitignore`). 30-second segments, 60 FPS, source at most 1080p. For training they are converted to Steam Deck resolution: scaled to a height of 800 and center-cropped to 1280x800 (`data/deck/`, ffmpeg `scale=-2:800:flags=area,crop=1280:800`, x264 crf 10).

| Clip | Source (id) | Segment | Content |
|---|---|---|---|
| forest_fog | A7U75TBSj4I | 0:05 | forest, fog, riding |
| horse_rain | ZnVfkUilXwo | 10:00 | mountain trail, riding |
| part2 | RPhby07VkDI | 10:00 | snow, HUD, combat |
| denis_fp | tI0McBGeun0 | 20:00 | Saint Denis, first-person view |
| denis_winter | sYeL1qvE9jo | 15:00 | Saint Denis, winter |
| denis_rain_night | 8MGW5xHmynA | 30:00 | Saint Denis, night, rain |
| denis_part49 | y48tfHIp5VU | 12:00 | Saint Denis, playthrough |
| bayou_night | pcJ4xcAblX0 | 12:00 | swamp, night |
| freeroam | PvdhkgLgY08 | 3:00 | free play, 4K |
| outskirts | BJPBaWvvNFg | 25:00 | outskirts of Saint Denis |
| pc60_a, pc60_b | sJ2xuPqc1LE | 10:00, 40:00 | playthrough, 21:9 cropped to 16:10 |
| town_shootout | bcKQ_q41k9A | 1:00 | shootout in town, cutscenes |

`horse_learn` is excluded (KPqkzw5b4JA is unavailable; `4HqgXzP9nE0`, 5:00 turned out to be a dark cutscene with black bars).

Caveats: the video is compressed by YouTube; some clips contain cutscenes and editing cuts; the source resolution is 1080p, not the Deck's 1280x800.
