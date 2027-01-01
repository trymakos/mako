// The glass of macOS 27.2's context menus: `mac_menu.rs` has its numbers and where each was read.
// Places are in pixels; depths, distances and blurs in points (DIPs), as the numbers are.

cbuffer MacMenu : register(b0) {
    float4 body;          // center.xy, half-size.xy of the glass
    float4 place;         // DPI scale, corner radius (px), dark, how much of it is there
    float4 hover;         // the highlighted row: center.xy, half-size.xy
    float4 pill;          // its corner radius (px), how much of it is there, 1: the parent's grey, that grey's alpha
    float4 accent;        // the selected row's colour, sRGB
    float4 crop;          // desktop crop origin relative to the window, width and height
    float4 sampling;      // reciprocal texture size, rotation, has desktop
    float4 frost;         // from the window's pixels to the pyramid's places (xy), from where it starts (zw)
    float4 blurs;         // the blur's radius at full opacity, the colour around's, has the pyramid, its pixels a point
    float4 depth_opacity; // how much of the blur there is at each depth of `depth_at`
    float4 depth_at;
    float4 lens;          // inner height and amount, outer height and amount
    float4 lens_out;      // the depths the outer lens comes in between, its opacity
    float4 fill;          // the wide blur's radius, how much it lightens, darkens, and is laid over
    float4 face;          // black, white, saturation, how much light it holds back
    float4 face_fill;     // straight alpha
    float4 bleed;         // reach, opacity, darkens with (1, 0) or not (0, 1)
    float4 bleed_face;    // black, white, saturation
    float4 shadow;        // how far down, deviation, opacity
    float4 ring;          // how far down, stroke, deviation, opacity
    float4 edge;          // the window's rim: black of the 1st and 2nd pixel outside, white inside, its px
    float4 rim;           // cos of its spread, of the soft one's, the soft one's bias, its height
    float4 text;          // vibrancy bias and scale, dark, what the light on the edge dodges by
    float4 tail;          // a balloon's: from the middle of its edge (px), which way or none (0), at a side (1)
    float4 zoom;          // as it grows: from where (xy), a pixel at rest for each of its own, 1 while it does
    float4 flank;         // a sheet's sides: cos of the dark's spread, its bias, what it takes; how far down all is
};

Texture2D<float4> desktop : register(t0);
Texture2D<float4> foreground : register(t1);
// What is behind, at a texel a point and halved again and again (`mac_pyramid.rs`).
Texture2D<float4> pyramid : register(t2);
SamplerState bilinear : register(s0);
SamplerState between_levels : register(s1);

static const float3 LUMA = float3(0.2126, 0.7152, 0.0722);

float2 desktop_place(float2 p) {
    float2 q = clamp(p - crop.xy, 0.5, max(crop.zw - 0.5, 0.5));
    if (sampling.z == 1.0) {
        q = float2(q.y, crop.z - q.x);
    } else if (sampling.z == 2.0) {
        q = crop.zw - q;
    } else if (sampling.z == 3.0) {
        q = float2(crop.w - q.y, q.x);
    }
    return q;
}

float3 sharp_at(float2 p) {
    return desktop.SampleLevel(bilinear, desktop_place(p) * sampling.xy, 0.0).rgb;
}

// The level of the pyramid a blur of `radius` points reads, as macOS 27's glass picks it
// (`level_of` in `mac_pyramid.rs`).
float level_of(float radius) {
    return max(log2(radius < 2.0 ? 0.5 * radius + 1.0 : radius), 0.0);
}

float3 pyramid_at(float2 p, float level) {
    if (blurs.z == 0.0) {
        return sharp_at(p);
    }
    // The pyramid is upright, as the crop is on the screen, and that of the glass at rest: with a
    // point of fewer pixels, as it grows, a blur of as many points is that of a finer level.
    level += log2(place.x / blurs.w);
    return pyramid.SampleLevel(between_levels, (p - frost.zw) * frost.xy, level).rgb;
}

// What is behind `p`, blurred by `radius` points.
float3 behind(float2 p, float radius) {
    return pyramid_at(p, level_of(radius));
}

// The wide blur filled back in: two places on a diagonal, a quarter of its level in points apart.
float3 wide_at(float2 p) {
    float level = level_of(fill.x);
    float2 off = 0.25 * level * place.x;
    return 0.5 * (pyramid_at(p + off, level) + pyramid_at(p - off, level));
}

// What runs in from around.
float3 far_at(float2 p) {
    return pyramid_at(p, level_of(blurs.y));
}

// Gaussian's integral from `x` on: erfc by Abramowitz and Stegun 7.1.27.
float erfc_of(float x) {
    float a = abs(x);
    float t = 1.0 + a * (0.278393 + a * (0.230389 + a * (0.000972 + a * 0.078108)));
    t *= t;
    float e = 1.0 / (t * t);
    return x < 0.0 ? 2.0 - e : e;
}

// How much of a pixel lies up to `s` pixels past its middle, along `way` (of length 1): the exact
// area. By the distance alone it is right only for an edge that runs along the pixels.
float share_of(float s, float2 way) {
    float a = max(max(abs(way.x), abs(way.y)), 0.0001);
    float b = max(min(abs(way.x), abs(way.y)), 0.0001);
    float t = max((a + b) * 0.5 - abs(s), 0.0);
    float most = abs(s) <= (a - b) * 0.5 ? 0.5 + abs(s) / a : 1.0 - t * t / (2.0 * a * b);
    return s < 0.0 ? 1.0 - most : most;
}

// A pixel two things share shows the light of both, not the middle of their numbers. A Mac mixes the
// numbers, and its pixels are too small for that to be seen; with one a point, a black line came out
// half as heavy again on the curves, in dots.
static const float LIGHT = 2.2;

float3 light_of(float3 c) {
    return pow(max(c, 0.0), LIGHT);
}

float3 shown_as(float3 light) {
    return pow(max(light, 0.0), 1.0 / LIGHT);
}

float3 mixed(float3 one, float3 other, float share) {
    [branch] if (share <= 0.0 || share >= 1.0) {
        return share <= 0.0 ? one : other;
    }
    return shown_as(lerp(light_of(one), light_of(other), share));
}

// The distance to a rectangle with macOS's continuous corners, negative inside: each corner reaches
// 1.528665 of its radius along the sides, and turns into a circle where there is no room for that
// (QuartzCore's `supercircle`, as `mako_ui::sdf::apple_supercircle_dist`). In pixels.
float corner_distance(float2 p, float2 half_size, float radius) {
    const float E = 1.528665;
    float r = min(radius, min(half_size.x, half_size.y));
    float2 a = abs(p);
    if (r <= 0.0001) {
        float2 q = a - half_size;
        return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0);
    }
    float2 k = saturate((E - half_size / r) / (E - 1.0));
    float er = E * r;
    float2 inner = a - half_size + lerp(er, r, max(k.x, k.y));
    float core = min(max(inner.x, inner.y), 0.0);
    float2 q = max((a - half_size + er) / er, 0.0);
    float len = length(q);
    float top = max(q.x, q.y);
    float t = top > 0.0 ? saturate(min(q.x, q.y) / top) : 0.0;
    float shape = (((-0.926054 * t + 3.15601) * t - 3.64122) * t + 1.26803) * t + 0.268531;
    float cont = len + 1.0 - 1.0 / (1.0 - saturate(len) * t * t * shape);
    float2 c = max(E * q - (E - 1.0), 0.0);
    float circle = length(c) / E + 1.0 - 1.0 / E;
    float side = q.y > q.x ? 1.0 : -1.0;
    float weight = saturate(0.5 - side + side * t);
    float2 mixed = lerp(cont, circle, k);
    return core + er * (lerp(mixed.x, mixed.y, weight) - 1.0);
}

// The tail of a balloon, a point 25.4 wide and 13 high with its feet and its tip rounded
// (`mac_popover.rs`): the distance to its outline, which runs into the edge of the glass, in points.
static const float2 FLANK = float2(0.715036, 0.699085); // out of its side
static const float2 FOOT = float2(15.99254, 7.8);       // the middle and the radius of the foot's round
static const float2 TIP = float2(5.18979, 5.46);        // how high the middle of the tip's is, and its radius

float tail_distance(float2 q) {
    // Along the edge from the middle of the tail, and out of the edge.
    bool aside = tail.z != 0.0;
    float2 on = aside ? q.yx : q;
    float deep = aside ? body.z : body.w;
    float2 at = float2(abs(on.x - tail.x), tail.y * on.y - deep) / place.x;
    float2 up = float2(-FLANK.y, FLANK.x);
    float2 to_foot = at - FOOT;
    float2 to_tip = at - float2(0.0, TIP.x);
    float d = dot(at - float2(0.0, 13.0), FLANK);
    if (dot(to_tip, up) > 0.0) {
        d = length(to_tip) - TIP.y;
    } else if (dot(to_foot, up) < 0.0) {
        // Past the middle of the foot's round the nearest edge is the glass's own: by the round still,
        // the tail seemed near again there, and its shadow had a step in it.
        d = at.x < FOOT.x ? FOOT.y - length(to_foot) : at.y;
    }
    // No wider than its feet, and no deeper than the middle of the glass.
    return max(d, max(at.x - FOOT.x, -at.y - deep / place.x));
}

// The distance to the glass, with its tail if it has one. In pixels.
float glass_distance(float2 q) {
    float d = corner_distance(q, body.zw, place.y);
    [branch] if (tail.y != 0.0) {
        d = min(d, tail_distance(q) * place.x);
    }
    return d;
}

// How the distance to a box of `half_size` changes at `q`, from `e` pixels to one side of it to as many
// to the other; with the tail when `tailed`. In a loop, so the distance is in the program once: written
// out for each side it was near twice as large, and no quicker.
float2 slope_at(float2 q, float2 half_size, float radius, float e, bool tailed) {
    float2 sum = 0.0;
    [loop] for (int i = 0; i < 4; ++i) {
        float back = (i & 1) != 0 ? -1.0 : 1.0;
        float2 to = i < 2 ? float2(back, 0.0) : float2(0.0, back);
        float d = corner_distance(q + to * e, half_size, radius);
        [branch] if (tailed) {
            d = min(d, tail_distance(q + to * e) * place.x);
        }
        sum += to * d;
    }
    return sum / (2.0 * e);
}

float2 length_one(float2 way) {
    float l = length(way);
    return l > 0.000001 ? way / l : float2(0.0, -1.0);
}

// What is written on the glass at `p`: smaller with it while it grows.
float4 written_at(float2 p) {
    [branch] if (zoom.w == 0.0) {
        return foreground.Load(int3(int2(p), 0));
    }
    float2 size;
    foreground.GetDimensions(size.x, size.y);
    float2 at = zoom.xy + (p - zoom.xy) * zoom.z - float2(0.0, flank.w);
    // What only slides is not made smaller, and stays as sharp as it is.
    float2 off = flank.w != 0.0 ? 0.0 : 0.25 * max(zoom.z, 1.0);
    if (any(at < 0.0) || any(at > size)) {
        return 0.0;
    }
    return 0.25 * (foreground.SampleLevel(bilinear, (at + off) / size, 0.0)
        + foreground.SampleLevel(bilinear, (at - off) / size, 0.0)
        + foreground.SampleLevel(bilinear, (at + float2(off.x, -off.y)) / size, 0.0)
        + foreground.SampleLevel(bilinear, (at + float2(-off.x, off.y)) / size, 0.0));
}

// Black, white and saturation in Rec. 709 YCbCr (`CA::ColorMatrix::set_ycc_composite`).
float3 graded(float3 c, float3 bws) {
    float y = bws.x + (bws.y - bws.x) * dot(c, LUMA);
    float cb = dot(c, float3(-0.1146, -0.3854, 0.5)) * bws.z;
    float cr = dot(c, float3(0.5, -0.4542, -0.0458)) * bws.z;
    return float3(y + 1.5748 * cr, y - 0.187324 * cb - 0.468124 * cr, y + 1.8556 * cb);
}

// The glass's face over `base`: brighter places are held back (with their colour made stronger),
// then its black, white and saturation, then its fill.
float3 face_of(float3 base) {
    float y = dot(base, LUMA);
    float scale = saturate(1.0 - y * face.w);
    float boost = 1.0 + 0.3 * (1.0 - scale);
    float3 held = lerp(scale * y, scale * base, boost);
    float3 c = saturate(graded(held, face.xyz));
    return lerp(c, face_fill.rgb, face_fill.a);
}

// A lens that is a quarter of a circle deep: all of `amount` at the edge, none `height` in.
float lens_shift(float depth, float height, float amount) {
    if (height <= 0.0) {
        return 0.0;
    }
    float x = saturate(depth / height);
    return amount * (1.0 - sqrt(saturate(x * (2.0 - x))));
}

// How much of the blur there is at `d` points from the edge (negative inside).
float blur_share(float d) {
    float w = depth_opacity.x;
    w = lerp(w, depth_opacity.y, saturate((d - depth_at.x) / max(depth_at.y - depth_at.x, 0.001)));
    w = lerp(w, depth_opacity.z, saturate((d - depth_at.y) / max(depth_at.z - depth_at.y, 0.001)));
    return d >= depth_at.w && d > depth_at.z ? depth_opacity.w : w;
}

// What is seen through the glass at `p`, `depth` points in, along `normal`.
float3 through_glass(float2 p, float depth, float2 normal) {
    float shift = lens_shift(depth, lens.x, lens.y);
    float2 at = p + normal * shift * place.x;
    float3 base = behind(at, blur_share(shift - depth) * blurs.x);
    // The wide blur filled back in, from where the pixel is, not where the lens looks: light
    // glass lifts the dark in it, dark glass damps the bright.
    float3 wide = wide_at(p);
    float3 filled_in = fill.z * min(base, wide) + fill.y * max(base, wide) + (1.0 - fill.y - fill.z) * base;
    base = lerp(filled_in, wide, fill.w);
    float outer = lens_out.z * saturate((-depth - lens_out.x) / max(lens_out.y - lens_out.x, 0.001));
    [branch] if (outer > 0.0) {
        float out_shift = lens_shift(depth, lens.z, lens.w);
        float2 out_at = p + normal * out_shift * place.x;
        base = lerp(base, behind(out_at, blur_share(out_shift - depth) * blurs.x), outer);
    }
    return base;
}

// The colour that runs in from around, over the face; `normal` is the way it comes from.
float3 with_bleed(float3 color, float2 p, float depth, float2 normal) {
    float3 seen = color;
    [branch] if (bleed.y > 0.0 && depth < bleed.x) {
        float shift = lens_shift(depth, bleed.x, bleed.x);
        float3 around = saturate(graded(far_at(p + normal * shift * place.x), bleed_face.xyz));
        float t = 1.0 - depth / bleed.x;
        float dim = bleed.z * saturate(dot(color, float3(0.2125, 0.7154, 0.0721))) + bleed.w;
        float m = dim * dim * t;
        seen = lerp(color, around, m * m * bleed.y);
    }
    return seen;
}

// The light on the top and bottom edges, a line and a soft one, of what a pixel `d` from the edge has
// inside it.
float edge_light(float d, float2 normal) {
    float reach = abs(normal.x) + abs(normal.y);
    float line_fall = 0.0;
    float soft_fall = 0.0;
    float count = 0.0;
    [unroll] for (int i = 0; i < 4; ++i) {
        float at = -(d + reach * (float(i) - 1.5) * 0.25) / place.x;
        float on = at >= 0.0 ? 1.0 : 0.0;
        count += on;
        line_fall += on * (at < 1.0 ? 1.0 - 0.75 * at : 0.0);
        soft_fall += on * (1.0 - saturate(at / rim.w));
    }
    line_fall /= max(count, 1.0);
    soft_fall /= max(count, 1.0);
    float sum = 0.0;
    [unroll] for (int side = 0; side < 2; ++side) {
        float c = dot(float2(0.0, side == 0 ? -1.0 : 1.0), normal);
        float line_lobe = saturate((c - rim.x) / (1.0 - rim.x));
        float soft_lobe = saturate((c - rim.y) / (1.0 - rim.y));
        float x = line_lobe * line_fall;
        float soft = soft_lobe * soft_fall;
        sum += x + soft / (1.0 + rim.z * (1.0 - soft));
    }
    return saturate(sum);
}

// What is left of the light just outside the sides of a sheet, `d` pixels out of it where its edge
// faces `way`: a line a point wide, darkest at the very sides. Of a pixel there it is told for the
// parts past the second pixel out of the edge, in the first and in the second, each where it is.
float3 past_flank(float2 p, float d, float2 way) {
    float3 from = max(float3(2.0, 0.0, 1.0), d - 0.5);
    float3 to = min(float3(1000.0, 1.0, 2.0), d + 0.5);
    float3 ends = min(to, place.x);
    float3 on_it = saturate((ends - from) / max(to - from, 0.001));
    float3 fall = 0.25 + 0.75 * saturate(0.5 * (from + ends) / place.x);
    float3 sum = 0.0;
    [unroll] for (int side = 0; side < 2; ++side) {
        float3 x = fall * saturate(((side == 0 ? way.x : -way.x) - flank.x) / (1.0 - flank.x));
        sum += x / (1.0 + flank.y * (1.0 - x));
    }
    float page = dot(sampling.w > 0.0 ? sharp_at(p) : 0.5.xxx, LUMA);
    return shown_as(lerp(1.0, light_of(1.0 - flank.z * sum * (3.0 - 2.0 * page)), on_it));
}

float4 mac_menu_pixel(float4 position : SV_Position) : SV_Target {
    float2 p = position.xy;
    float dpi = place.x;
    bool dark = place.z > 0.5;
    float2 q = p - body.xy;
    float d = glass_distance(q);
    bool tailed = tail.y != 0.0;
    // The way the outline faces here, and the way out of the glass that bends what is seen through it.
    // Under a tail the nearest edge is now on its left, now on its right: a Mac smooths the way out of
    // such a shape by 3 points (`gradientSmoothing` of `CASDFGeneratorRequest`), or the lens would
    // look two ways at once there and show a seam. That is a mean over 3 * sqrt(3) to each side, and
    // it is shorter than 1 where the two ways meet.
    // What runs in from around reaches far deeper than the lens, to where two sides are as near, on the
    // diagonal from each corner: there `from` turns over half the depth, or a large panel over a dark
    // bar and a light page has a seam from its corners inwards.
    float2 way = float2(0.0, -1.0);
    float2 normal = 0.0;
    float2 from = 0.0;
    float smooth = tailed ? 5.2 * dpi : 0.5;
    [loop] for (int turn = 0; turn < 3; ++turn) {
        bool asked = turn == 0 ? abs(d) < 3.0 || (d < 0.0 && !tailed)
            : turn == 1 ? tailed && d < 3.0
            : d < 0.0 && bleed.y > 0.0 && -d < bleed.x * dpi;
        [branch] if (asked) {
            float2 slope = slope_at(q, body.zw, place.y, turn == 0 ? 0.5 : turn == 1 ? smooth : max(smooth, -0.5 * d), tailed);
            if (turn == 0) {
                way = length_one(slope);
                normal = way;
            } else if (turn == 1) {
                normal = slope;
            } else {
                from = slope / max(length(slope), 1.0);
            }
        }
    }
    // Of this pixel: the glass, the white line inside its edge, and the pixels outside it.
    float inside = share_of(-d, way);
    float white = inside - share_of(-edge.w - d, way);
    float to_first = share_of(1.0 - d, way);
    float to_second = share_of(2.0 - d, way);

    // How far, in points, the shade across the lower edge and the window's shadow are from here.
    float2 lower = 0.0;
    [loop] for (int which = 0; which < 2; ++which) {
        [branch] if (which == 0 ? inside > 0.0 : inside < 1.0) {
            float far = glass_distance(q - float2(0.0, (which == 0 ? ring.x : shadow.x) * dpi)) / dpi;
            lower = which == 0 ? float2(far, lower.y) : float2(lower.x, far);
        }
    }

    float3 color = 0.0;
    float lit_pill = 0.0;
    [branch] if (inside > 0.0) {
        float depth = max(-d, 0.0) / dpi;
        if (sampling.w > 0.0) {
            color = face_of(through_glass(p, depth, normal));
            color = with_bleed(color, p, depth, from);
        } else {
            color = face_of(dark ? 0.0.xxx : 1.0.xxx);
        }
        // Its shade across the lower edge, only on the glass.
        float round_low = lower.x;
        float across = 0.7071 / ring.z;
        float shade = saturate(0.5 * erfc_of(round_low * across) - 0.5 * erfc_of((round_low + ring.y) * across));
        color *= 1.0 - ring.w * shade;
        [branch] if (depth < rim.w + 1.0) {
            float light = edge_light(d, normal / max(length(normal), 0.001));
            float3 lit = saturate(graded(color, float3(0.125, 0.9, 1.0)) / (1.0 - text.w));
            color = lerp(color, lit, light);
        }
        // Finer than the display's steps, so soft gradients show no bands.
        color = saturate(color + (frac(52.9829189 * frac(dot(p, float2(0.06711056, 0.00583715)))) - 0.5) / 255.0);
    }

    // The highlighted row: the accent, or the grey of a row whose submenu has the pointer.
    float3 glass = color;
    [branch] if (pill.y > 0.001 && all(abs(p - hover.xy) < hover.zw + 1.0)) {
        float2 on = p - hover.xy;
        float2 out_of_row = length_one(slope_at(on, hover.zw, pill.x, 0.5, false));
        float of_row = share_of(-corner_distance(on, hover.zw, pill.x), out_of_row);
        if (pill.z < 0.5) {
            glass = mixed(glass, lerp(glass, accent.rgb, pill.y), of_row);
            lit_pill = of_row * pill.y;
        } else {
            float3 vivid = saturate(text.y * glass + text.x);
            glass = mixed(glass, lerp(glass, vivid, pill.w * pill.y), of_row);
        }
    }

    // The window's white rim, over everything just inside its edge.
    glass = mixed(glass, lerp(glass, 1.0, edge.z), white / max(inside, 0.0001));

    float4 out_glass = float4(glass, 1.0);
    // Around the glass, all its window has of the Mac's window server: a shadow and a black line
    // just outside the edge. What the glass would draw out there is cut off at the window.
    [branch] if (inside < 1.0) {
        float cast = shadow.z * 0.5 * erfc_of(lower.y / (1.4142 * shadow.y));
        float3 shares = max(float3(1.0 - to_second, to_first - inside, to_second - to_first), 0.0);
        float3 lets = (1.0 - cast) * float3(1.0, 1.0 - edge.x, 1.0 - edge.y);
        [branch] if (flank.z > 0.0 && d < dpi + 1.0) {
            lets *= past_flank(p, d, way);
        }
        // DWM lays this over the page by its numbers, so what is left of the page is told in those:
        // by itself for the black, which is the same over any page.
        float through = dot(shares, light_of(lets));
        out_glass = float4(0.0, 0.0, 0.0, 1.0 - shown_as(through.xxx).x);
        [branch] if (inside > 0.0) {
            float3 page = sampling.w > 0.0 ? sharp_at(p) : glass;
            float3 seen = shown_as(inside * light_of(glass) + through * light_of(page));
            float3 most = (1.0 - seen) / max(1.0 - page, 0.001);
            float left = min(dot(shares, lets), min(most.r, min(most.g, most.b)));
            out_glass = float4(max(seen - page * left, 0.0), 1.0 - left);
        }
    }
    out_glass *= place.w;

    float4 top = written_at(p);
    // What is written in the label colours (pure black, or white in dark) is vibrant; the rest, and
    // what stands on the accent, keeps its own.
    float mask = dark ? top.a - min(top.r, min(top.g, top.b)) : max(top.r, max(top.g, top.b));
    [branch] if (top.a > 0.0 && mask < 1.5 / 255.0) {
        float3 vivid = saturate(text.y * color + text.x);
        top.rgb = lerp(vivid * top.a, top.rgb, lit_pill);
    }
    top *= inside * place.w;
    return top + out_glass * (1.0 - top.a);
}
