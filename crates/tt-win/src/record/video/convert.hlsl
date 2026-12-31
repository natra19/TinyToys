// Crop (done by the upload), scale, tone map, click rings and RGB to BT.709 studio range NV12.
// The same rules as `tt_core::capture::tone_map` and `record::colour`.

cbuffer Settings : register(b0) {
    float2 source_size;
    float2 video_size;
    float white;        // 0 for 8-bit input
    float ring_count;
    float ring_radius;
    float padding;
    float4 rings[4];
};

Texture2D<float4> source : register(t0);
SamplerState smooth : register(s0);

float4 vertex(uint id : SV_VertexID) : SV_Position {
    float2 corner = float2((id << 1) & 2, id & 2);
    return float4(corner * float2(2, -2) + float2(-1, 1), 0, 1);
}

float3 srgb(float3 linear_value) {
    return linear_value <= 0.0031308 ? linear_value * 12.92
                                     : 1.055 * pow(linear_value, 1.0 / 2.4) - 0.055;
}

float3 colour(float2 at) {
    float3 c = source.SampleLevel(smooth, at, 0).rgb;
    if (white > 0) {
        // saturate turns NaN into 0
        c = srgb(saturate(c / white));
    }
    float2 pixel = at * source_size;
    for (int i = 0; i < 4; i++) {
        float from_centre = distance(pixel, rings[i].xy);
        if (i < ring_count && from_centre <= ring_radius && from_centre >= ring_radius - 4) {
            c = lerp(c, float3(1.0, 0.8, 0.0), 0.85);
        }
    }
    return c;
}

float brightness(float3 c) {
    return dot(c, float3(0.2126, 0.7152, 0.0722));
}

float4 luma(float4 position : SV_Position) : SV_Target {
    float y = brightness(colour(position.xy / video_size));
    return float4((16 + 219 * y) / 255, 0, 0, 1);
}

// Half the size: each sample sits between four pixels and takes their mean.
float4 chroma(float4 position : SV_Position) : SV_Target {
    float3 c = colour(position.xy / (video_size / 2));
    float y = brightness(c);
    float2 uv = float2((c.b - y) / 1.8556, (c.r - y) / 1.5748);
    return float4((128 + 224 * uv) / 255, 0, 1);
}
