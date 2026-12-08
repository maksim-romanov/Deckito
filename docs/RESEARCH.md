# Заметки исследования (2026-12-07)

Сводка отчётов четырёх агентов. Метки: **[V]** подтверждено источником, **[M]** по памяти, **[E]** оценка. Проверять перед опорой на цифры.

## Что передовое
- DLSS 4 делит сеть на две части: тяжёлая раз на пару кадров, лёгкая на каждый сгенерированный (около 1 мс на 4K на RTX 5090, тензорные ядра) [V] https://research.nvidia.com/labs/adlr/DLSS4
- FSR 3 FG открыт в FidelityFX SDK (MIT): оптический поток + интерполяция + замена swapchain для темпа; HUD тремя способами; база рекомендована от 60 FPS [V] https://gpuopen.com/manuals/fidelityfx_sdk/techniques/super-resolution-interpolation/ и https://github.com/GPUOpen-LibrariesAndSDKs/FidelityFX-SDK
- FSR 4 ML FG только RDNA4 [V] https://gpuopen.com/learn/amd-fsr-redstone-developers-neural-rendering/
- Векторы игры полезны, но недостаточны (тени, отражения, HUD) [V] https://research.nvidia.com/labs/adlr/DLSS4 и https://sgvr.kaist.ac.kr/?p=4476

## Модели для малого бюджета
- ANVIL (2026): свёрточная U-Net 0,86-2,7 млн параметров, без обучаемого потока [V] https://arxiv.org/html/2603.26835v2
- Mob-FGSR (SIGGRAPH 2024): перенос по векторам игры и глубине, без нейросети [V] https://mob-fgsr.github.io
- GFFE (Intel): экстраполяция без G-буфера [V] https://arxiv.org/abs/2406.18551
- RIFE (MIT), IFRNet (MIT), EMA-VFI и VFIMamba (Apache-2.0) слишком тяжёлы для 2-3 мс [E]

## Проекты и образцы
- `afmf-linux` (MIT, C, 2026): слой Vulkan, оптический поток FidelityFX на GLSL, блоки 8 или 16 пикселей, перенос по половине вектора, маска HUD, потоки записи и показа, регулятор. На Steam Deck не проверялся; один разработчик; цифры не перепроверены [V по коду]
- FidelityFX SDK: шейдеры потока и интерполяции MIT; код слоя под Windows [V]
- lsfg-vk v2+: CC BY-NC-ND, копировать нельзя; v1.0.0 под MIT, но его шейдеры берутся из платной программы [V]
- Rust: каркасы слоёв `EHfive/ash-layer` и `exellian/vulkan-layer-rs`, оба молодые [V по описанию]; готового Rust-проекта по теме нет

## Железо Deck
- Нет cooperative matrix на RDNA2 [V, частично] https://docs.vulkan.org/features/latest/features/proposals/VK_KHR_cooperative_matrix.html
- Целочисленное скалярное произведение в Vulkan 1.3, доступность на Deck проверить `vulkaninfo` [нужно проверить]
- Оценка бюджета: 2-5 мс на кадр, ближе к 3 [E]

## Ловушки (из проектов)
- Мало изображений swapchain под gamescope; FIFO заменять на MAILBOX
- Два слоя генерации кадров конфликтуют
- vkd3d может занять все очереди вычислений
- Аллокации в хуке present на потоке игры

## Предобученные модели как потолок качества (2026-12-07, Mac, CPU)

Те же клипы и тройки кадров, что в `ROADMAP.md` (ширина 480, вход i и i+2, эталон i+1). Выигрыш PSNR над усреднением, среднее по `part2`, `forest_fog`, `horse_rain`. Запуск: `lab-sota/compare.py`, операции: `lab-sota/flops.py`.

| Модель | Выигрыш, dB | Параметры (из размера файла) | Операции на кадр 1280x800 |
|---|---|---|---|
| Наш классический метод (DIS + два потока + статичные пиксели) | +2,6 | нет обучения | малы |
| RIFE 4.26 | +1,5 | около 5 млн | 24 GMAC |
| RIFE 4.25 lite | +0,4 | около 5 млн | не мерили |
| IFRNet-S | **+4,7** | около 2,8 млн | 117 GMAC |
| IFRNet | +4,8 | около 5 млн | 206 GMAC |
| IFRNet-L | +5,0 | около 20 млн | не мерили |
| EMA-VFI small | +4,8 | около 14 млн | 234 GMAC |
| EMA-VFI | +4,9 | около 64 млн | не мерили |
| VFIMamba | не запущена | нужен CUDA-пакет `mamba_ssm` | не мерили |

Оговорки: RIFE мог проиграть из-за настроек запуска (масштаб, отступы), я их не подбирал. IFRNet и EMA обучены на PSNR, а RIFE на внешний вид, так что PSNR их предпочитает. Видео сжато YouTube. Время на CPU Mac к Deck отношения не имеет.

Бюджет Deck: RDNA2 с 8 блоками даёт порядка 0,8 TMAC/s в пике FP32 (оценка по спецификации, не мерил), то есть 117 GMAC это около 150 мс против цели 2-3 мс.

