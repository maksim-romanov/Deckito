import { z } from "astro/zod";

const REQUIRED_LAYERS = ["depth", "edges"] as const;
const PER_SLOT_LAYERS = ["flow", "holes", "fallback", "from_previous", "from_current"] as const;

const fileList = z.array(z.string().min(1));

export const sceneManifestSchema = z
  .object({
    id: z.string().min(1),
    title: z.string().min(1),
    short: z.string().min(1),
    order: z.number(),
    caption: z.string(),
    fps: z.number().positive(),
    times: z.array(z.number().gt(0).lt(1)).min(1),
    real: fileList.min(2),
    generated: z.array(fileList),
    thumbs: z.object({ real: fileList, generated: z.array(fileList) }),
    layers: z.record(z.string(), z.string().min(1)),
    featured: z.number().int().nonnegative(),
  })
  .superRefine((scene, context) => {
    const problem = (message: string): void => context.addIssue({ code: "custom", message });
    const pairs = scene.real.length - 1;
    if (scene.generated.length !== pairs) problem(`needs ${pairs} generated groups, has ${scene.generated.length}`);
    for (const group of scene.generated) {
      if (group.length !== scene.times.length) problem(`a generated group needs ${scene.times.length} frames`);
    }
    if (scene.thumbs.real.length !== scene.real.length) problem("thumbs.real must match real");
    if (scene.thumbs.generated.length !== scene.generated.length) problem("thumbs.generated must match generated");
    if (scene.featured >= pairs) problem(`featured ${scene.featured} is outside ${pairs} pairs`);
    const required = [
      ...REQUIRED_LAYERS,
      ...PER_SLOT_LAYERS.flatMap((layer) => scene.times.map((_, slot) => `${layer}_${slot + 1}`)),
    ];
    for (const name of required) if (scene.layers[name] === undefined) problem(`missing layer ${name}`);
  });

export type SceneManifest = z.infer<typeof sceneManifestSchema>;

export function parseSceneManifest(source: string, raw: unknown): SceneManifest {
  const result = sceneManifestSchema.safeParse(raw);
  if (result.success) return result.data;
  const details = result.error.issues.map((issue) => `${issue.path.join(".") || "scene"}: ${issue.message}`);
  throw new Error(`${source} is not a valid scene:\n  ${details.join("\n  ")}`);
}
