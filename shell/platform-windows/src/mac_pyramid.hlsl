// What is behind a macOS menu, halved again and again: see `mac_pyramid.rs`.

cbuffer Halving : register(b0) {
    float4 texel; // 1 / the size drawn on (xy), 1 / the desktop texture's size (zw)
    float4 crop;  // the desktop crop's width and height in pixels, pixels a point, rotation
};

Texture2D<float4> source : register(t0);
SamplerState bilinear : register(s0);

float2 desktop_place(float2 p) {
    float2 q = clamp(p, 0.5, max(crop.xy - 0.5, 0.5));
    if (crop.w == 1.0) {
        q = float2(q.y, crop.x - q.x);
    } else if (crop.w == 2.0) {
        q = crop.xy - q;
    } else if (crop.w == 3.0) {
        q = float2(crop.y - q.y, q.x);
    }
    return q;
}

// Level 0: a texel a point, four taps taking in the pixels it covers.
float4 pyramid_first(float4 position : SV_Position) : SV_Target {
    float2 centre = position.xy * crop.z;
    float reach = max(crop.z - 1.0, 0.0) * 0.5;
    float3 sum = 0.0;
    [unroll] for (int i = 0; i < 4; ++i) {
        float2 off = float2((i & 1) ? reach : -reach, (i & 2) ? reach : -reach);
        sum += source.SampleLevel(bilinear, desktop_place(centre + off) * texel.zw, 0.0).rgb;
    }
    return float4(sum * 0.25, 1.0);
}

float3 level_tap(float2 at) {
    return source.SampleLevel(bilinear, at, 0.0).rgb;
}

// Each next level, half the size of the one before: macOS 27's Gaussian of thirteen taps, a texel
// of the new level apart (its weights as its kernel has them: they add up to one).
float4 pyramid_halve(float4 position : SV_Position) : SV_Target {
    float2 at = position.xy * texel.xy;
    float2 x = float2(texel.x, 0.0);
    float2 y = float2(0.0, texel.y);
    float3 sum = 0.1054688 * level_tap(at);
    sum += 0.09021 * (level_tap(at + x) + level_tap(at - x) + level_tap(at + y) + level_tap(at - y));
    sum += 0.0770874 * (level_tap(at + x + y) + level_tap(at + x - y) + level_tap(at - x + y) + level_tap(at - x - y));
    sum += 0.0563354 * (level_tap(at + 2.0 * x) + level_tap(at - 2.0 * x) + level_tap(at + 2.0 * y) + level_tap(at - 2.0 * y));
    return float4(sum, 1.0);
}
