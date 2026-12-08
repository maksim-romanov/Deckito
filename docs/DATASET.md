# Датасет

Клипы с YouTube, только для локальных экспериментов (в git не попадают, `data/` в `.gitignore`). Отрезки по 30 секунд, 60 FPS, исходник не выше 1080p. Для обучения приведены к разрешению Steam Deck: масштаб по высоте до 800 и центральная обрезка до 1280x800 (`data/deck/`, ffmpeg `scale=-2:800:flags=area,crop=1280:800`, x264 crf 10).

| Клип | Источник (id) | Отрезок | Что там |
|---|---|---|---|
| forest_fog | A7U75TBSj4I | 0:05 | лес, туман, езда |
| horse_rain | ZnVfkUilXwo | 10:00 | горная тропа, езда |
| part2 | RPhby07VkDI | 10:00 | снег, HUD, бой |
| denis_fp | tI0McBGeun0 | 20:00 | Saint Denis, вид от первого лица |
| denis_winter | sYeL1qvE9jo | 15:00 | Saint Denis, зима |
| denis_rain_night | 8MGW5xHmynA | 30:00 | Saint Denis, ночь, дождь |
| denis_part49 | y48tfHIp5VU | 12:00 | Saint Denis, прохождение |
| bayou_night | pcJ4xcAblX0 | 12:00 | болото, ночь |
| freeroam | PvdhkgLgY08 | 3:00 | свободная игра 4K |
| outskirts | BJPBaWvvNFg | 25:00 | окраины Saint Denis |
| pc60_a, pc60_b | sJ2xuPqc1LE | 10:00, 40:00 | прохождение, 21:9 обрезано до 16:10 |
| town_shootout | bcKQ_q41k9A | 1:00 | перестрелка в городе, катсцены |

Исключён `horse_learn` (KPqkzw5b4JA недоступен; `4HqgXzP9nE0`, 5:00 оказался тёмной катсценой с чёрными полосами).

Оговорки: видео сжато YouTube; часть клипов с катсценами и монтажными склейками; разрешение исходника 1080p, а не 1280x800 с Deck.
