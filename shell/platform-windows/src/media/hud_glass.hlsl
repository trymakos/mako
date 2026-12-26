// What is behind the player's glass, one room beside the other in one small picture: each is what the
// film or the picture has around a piece of glass, as far as that sees.

Texture2D<float4> drawn : register(t0);
SamplerState between : register(s0);

cbuffer Room : register(b0) {
    // From a place in the small picture to the one it is of (`xy`), and one over the size of that.
    float4 from;
    // What is behind it where it is not opaque.
    float4 ground;
};

float4 room_ps(float4 at : SV_Position) : SV_Target {
    // Past the edge of the window goes on what is at that edge.
    float4 seen = drawn.SampleLevel(between, (at.xy + from.xy) * from.zw, 0);
    return float4(seen.rgb + ground.rgb * (1 - seen.a), 1);
}
