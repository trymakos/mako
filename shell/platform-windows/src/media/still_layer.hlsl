// What is looked at in Mako Media (a picture, the pages of a document), drawn by the display's card.
//
// Each piece is four corners made from SV_VertexID: no vertex buffer.

Texture2D<float4> dots : register(t0);
SamplerState between : register(s0);

cbuffer Piece : register(b0) {
    // Where it goes, in dots of the area: x, y, width, height.
    float4 place;
    // How large the area is, where it begins in the window, and how high the window is.
    float4 area;
    // Two colours, not multiplied by their alpha.
    float4 first;
    float4 other;
    // What it is, and the side of a square.
    float kind;
    float side;
    float2 unused;
};

static const float PLAIN = 0;
static const float SQUARES = 1;
static const float GROUND = 2;

struct Corner {
    float4 at : SV_Position;
    float2 uv : TEXCOORD0;
};

Corner still_vs(uint i : SV_VertexID) {
    float2 corner = float2(i & 1, i >> 1);
    float2 at = (place.xy + corner * place.zw) / area.xy;
    Corner made;
    made.at = float4(at.x * 2 - 1, 1 - at.y * 2, 0, 1);
    made.uv = corner;
    return made;
}

float4 still_ps(Corner corner) : SV_Target {
    float4 seen = dots.Sample(between, corner.uv);
    float4 colour = first;
    if (kind == SQUARES) {
        float2 square = floor((corner.at.xy - place.xy) / side);
        colour = fmod(square.x + square.y, 2) != 0 ? other : first;
    } else if (kind == GROUND) {
        // What the window itself has behind everything, from its top to its bottom.
        colour.rgb = lerp(first.rgb, other.rgb, saturate((corner.at.y + area.z) / area.w));
    } else if (kind != PLAIN) {
        return seen;
    }
    return float4(colour.rgb * colour.a, colour.a);
}

// Makes a part of a picture in another size, out of all of it: what `pictures::scaled` does where
// there is no card to do it.
cbuffer Cut : register(b1) {
    // How many dots of the picture one takes, across and down.
    float2 step_by;
    // Where the part begins, in dots of the size it is made in.
    float2 part_from;
    // How large the picture is.
    float2 all;
    float way;
    float cut_unused;
};

static const float WAY_SQUARES = 0;
static const float WAY_BETWEEN = 1;

float4 cut_vs(uint i : SV_VertexID) : SV_Position {
    float2 corner = float2(i & 1, i >> 1);
    return float4(corner.x * 2 - 1, 1 - corner.y * 2, 0, 1);
}

float4 cut_ps(float4 at : SV_Position) : SV_Target {
    float2 i = floor(at.xy) + part_from;
    int2 last = int2(all) - 1;
    if (way == WAY_SQUARES) {
        return dots.Load(int3(min(int2((i + 0.5) * step_by), last), 0));
    }
    if (way == WAY_BETWEEN) {
        float2 spot = clamp((i + 0.5) * step_by - 0.5, 0, float2(last));
        int2 one = int2(spot);
        int2 next = min(one + 1, last);
        float2 share = spot - float2(one);
        float4 above = lerp(dots.Load(int3(one, 0)), dots.Load(int3(next.x, one.y, 0)), share.x);
        float4 below = lerp(dots.Load(int3(one.x, next.y, 0)), dots.Load(int3(next, 0)), share.x);
        return lerp(above, below, share.y);
    }
    // Smaller: the mean of what it covers.
    float2 from = i * step_by;
    float2 to = max(min((i + 1) * step_by, all), from + 1e-3);
    int2 first = min(int2(from), last);
    int2 end = clamp(int2(ceil(to)), first + 1, int2(all));
    float4 sum = 0;
    [loop] for (int y = first.y; y < end.y; y++) {
        float high = max(min(y + 1.0, to.y) - max((float)y, from.y), 0);
        [loop] for (int x = first.x; x < end.x; x++) {
            float wide = max(min(x + 1.0, to.x) - max((float)x, from.x), 0);
            sum += dots.Load(int3(x, y, 0)) * (wide * high);
        }
    }
    return sum / ((to.x - from.x) * (to.y - from.y));
}
