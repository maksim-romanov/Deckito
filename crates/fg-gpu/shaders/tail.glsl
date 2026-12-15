// Steps that follow the blend: the border fade, the vignette and the HUD of the presented frame. Shared by the
// interpolation pass and the learned-blend pass.

layout(push_constant) uniform Params {
    ivec2 size;
    float t;
    float consistencyLow;
    float consistencyHigh;
    float hudTolerance;
    float occlusionLow;
    float occlusionHigh;
    float farTolerance;
    float vignette;
    int layer;
} params;

// 1 inside the screen and further than BORDER_FADE pixels from its edge, 0 outside.
const float BORDER_FADE = 4.0;
float borderWeight(vec2 position) {
    const vec2 distance = min(position + 0.5, vec2(params.size) - 0.5 - position);
    return clamp(min(distance.x, distance.y) / BORDER_FADE + 0.125, 0.0, 1.0);
}

const float HUD_COLOUR_EPSILON = 0.02;
const float HUD_MASK_LOW = 0.03;
const float HUD_MASK_HIGH = 0.13;
const float HUD_SNAP_LOW = 0.75;
const float HUD_SNAP_HIGH = 0.90;
const float HUD_DEVIATION_CAP = 0.10;

// The smallest share of the presented pixel that is HUD, given the scene under it and a HUD colour in
// [0, 1]. Differences up to hudTolerance are the game's post-processing. A share close to 1 snaps to 1.
float hudCoverage(vec3 presented, vec3 scene) {
    const vec3 difference = presented - scene;
    const vec3 denoised = scene + sign(difference) * max(abs(difference) - params.hudTolerance, 0.0);
    const vec3 byDarkening = vec3(greaterThan(scene, vec3(HUD_COLOUR_EPSILON))) * (1.0 - denoised / max(scene, HUD_COLOUR_EPSILON));
    const vec3 byLightening = vec3(lessThan(scene, vec3(1.0 - HUD_COLOUR_EPSILON))) * ((denoised - scene) / max(1.0 - scene, HUD_COLOUR_EPSILON));
    const vec3 bound = max(byDarkening, byLightening);
    const float coverage = clamp(max(bound.r, max(bound.g, bound.b)), 0.0, 1.0);
    return coverage + (1.0 - coverage) * smoothstep(HUD_SNAP_LOW, HUD_SNAP_HIGH, coverage);
}

// The HUD of the presented frame over the generated scene; the scene seen through a translucent element
// may differ from the real current scene by at most HUD_DEVIATION_CAP per channel.
vec3 composeHud(vec3 generated, vec3 presented, vec3 scene) {
    const float coverage = hudCoverage(presented, scene);
    const vec3 deviation = clamp(generated - scene, -HUD_DEVIATION_CAP, HUD_DEVIATION_CAP);
    const vec3 withHud = clamp(presented + (1.0 - coverage) * deviation, 0.0, 1.0);
    return mix(generated, withHud, smoothstep(HUD_MASK_LOW, HUD_MASK_HIGH, coverage));
}

// 0 in the middle and rising to 1 in the corners past the vignette radius: there the nearer
// real frame is shown, since content entering from outside the screen has no source.
float vignetteWeight(vec2 position) {
    if (params.vignette <= 0.0) {
        return 0.0;
    }
    return smoothstep(params.vignette, 1.41421356, length((position - 0.5) * 2.0));
}
