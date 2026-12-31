// Everything on screen is an instanced quad. Its kind picks the shape drawn in the pixel shader,
// which works out edges and glows itself, so nothing needs a blur pass. Output is premultiplied.

cbuffer Frame : register(b0) {
    float2 size;
    float unit;
    float corner;
    // Edge light. Positions along the edge run from 0 to 1, clockwise from the top left.
    float4 body;
    float4 tip;
    float lightStart;
    float lightLength;
    float thickness;
    float calm;
    float2 wavePhase;
    float glowSize;
    float time;
    float auroraStrength;
    float level;
    float2 unused;
};

Texture2D sprite : register(t0);
Texture2D aurora : register(t1);
SamplerState smooth : register(s0);

struct Quad {
    float4 place : Q0;  // centre, half size
    float4 turn : Q1;   // cosine, sine, kind, parameter
    float4 color : Q2;
    float4 extra : Q3;  // mostly the texture area
    float4 glow : Q4;
};

struct Pixel {
    float4 position : SV_Position;
    float2 local : L;
    float2 uv : U;
    nointerpolation float4 turn : T;
    nointerpolation float2 halfSize : H;
    nointerpolation float4 color : C;
    nointerpolation float4 extra : E;
    nointerpolation float4 glow : G;
};

Pixel quadVertex(uint id : SV_VertexID, Quad quad) {
    float2 side = float2(id & 1, id >> 1) * 2 - 1;
    float2 local = side * quad.place.zw;
    float2 at = quad.place.xy + float2(local.x * quad.turn.x - local.y * quad.turn.y, local.x * quad.turn.y + local.y * quad.turn.x);
    Pixel o;
    o.position = float4(at / size * float2(2, -2) + float2(-1, 1), 0, 1);
    o.local = local;
    o.uv = lerp(quad.extra.xy, quad.extra.zw, side * 0.5 + 0.5);
    o.turn = quad.turn;
    o.halfSize = quad.place.zw;
    o.color = quad.color;
    o.extra = quad.extra;
    o.glow = quad.glow;
    return o;
}

float4 paint(float3 rgb, float a) { return float4(rgb * a, a); }
float4 over(float4 top, float4 below) { return top + below * (1 - top.a); }

// Less than one step of 8-bit colour, so wide gradients do not show bands.
float4 dither(float4 color, float2 at) {
    float noise = frac(52.9829189 * frac(dot(at, float2(0.06711056, 0.00583715)))) - 0.5;
    color.rgb = clamp(color.rgb + noise / 255, 0, color.a);
    return color;
}

float roundedBox(float2 p, float2 halfSize, float radius) {
    float2 q = abs(p) - halfSize + radius;
    return length(max(q, 0)) + min(max(q.x, q.y), 0) - radius;
}

float fadeOut(float distance, float reach) {
    float left = saturate(1 - max(distance, 0) / max(reach, 0.001));
    return left * left;
}

// Shapes: colour inside, glow colour outside. glow.a is the glow's strength.
float4 shape(Pixel p, float distance, float reach) {
    float4 face = paint(p.color.rgb, p.color.a * saturate(0.5 - distance));
    return over(face, paint(p.glow.rgb, saturate(p.glow.a * fadeOut(distance, reach))));
}

float4 edgeLight(float2 at) {
    // The position along the edge turns smoothly inside a wide corner, or the light would crease on the diagonal.
    float turn = 220 * unit;
    float2 half_ = size / 2;
    float2 p = at - half_;
    float2 inner = half_ - turn;
    float cornerLength = 2 * (turn - corner) + 1.5707963 * corner;
    float2 straight = 2 * inner;
    float around = 2 * (straight.x + straight.y) + 4 * cornerLength;
    float2 q = abs(p) - inner;
    float along;
    if (q.x > 0 && q.y > 0) {
        float angle = atan2(q.x, q.y) / 1.5707963;  // 0 on the horizontal side, 1 on the vertical one
        if (p.y < 0) along = p.x > 0 ? straight.x + angle * cornerLength : around - angle * cornerLength;
        else along = p.x > 0 ? straight.x + cornerLength + straight.y + (1 - angle) * cornerLength
                             : 2 * (straight.x + cornerLength) + straight.y + angle * cornerLength;
    } else if (q.y > q.x) {
        along = p.y < 0 ? p.x + inner.x : straight.x + 2 * cornerLength + straight.y + inner.x - p.x;
    } else {
        along = p.x > 0 ? straight.x + cornerLength + p.y + inner.y
                        : 2 * straight.x + 3 * cornerLength + straight.y + inner.y - p.y;
    }
    float from = frac(along / around - lightStart);
    if (from > lightLength) return 0;

    float part = from / lightLength;
    float taper = pow(sin(3.14159265 * part), 0.45);
    float wave = 1 + 0.28 * sin(from * 46 + wavePhase.x) + 0.2 * sin(from * 83 + wavePhase.y);
    float width = thickness * taper * wave;
    float3 rgb = lerp(tip.rgb, body.rgb, saturate(taper * 2.6 - 1.4));
    float strength = calm * saturate(taper * 2);
    float inside = -roundedBox(p, half_, corner);
    float core = strength * smoothstep(-1, 1, width * 0.6 - inside);
    float reach = (width * 3 + 16 * unit) / 2;
    float halo = 0.85 * strength / (1 + exp((inside - reach) * 1.7 / glowSize));
    return over(paint(rgb, core), paint(rgb, halo));
}

float4 quadPixel(Pixel p) : SV_Target {
    int kind = (int)p.turn.z;
    float parameter = p.turn.w;
    if (kind == 0) {  // image: parameter = corner radius, glow.x = soft sides
        float3 rgb = sprite.Sample(smooth, p.uv).rgb * p.color.rgb;
        float a = p.color.a * saturate(0.5 - roundedBox(p.local, p.halfSize, parameter));
        if (p.glow.x > 0) a *= saturate((1 - abs(p.local.x) / p.halfSize.x) / (2 * p.glow.x));
        return paint(rgb, a);
    }
    if (kind == 1) {  // glyphs: face, tight halo and wide glow in r, g and b; parameter = darkness of the halo
        float3 t = sprite.Sample(smooth, p.uv).rgb;
        float4 below = over(paint(p.glow.rgb, saturate(p.glow.a * t.b)), paint(0, saturate(parameter * t.g)));
        return over(paint(p.color.rgb, t.r), below) * p.color.a;
    }
    if (kind == 2) {  // line with round ends: parameter = half width
        float reach = p.halfSize.x - parameter - 1;
        float distance = length(float2(max(abs(p.local.x) - reach, 0), p.local.y)) - parameter;
        return paint(p.color.rgb, p.color.a * saturate(0.5 - distance));
    }
    if (kind == 3) {  // four-pointed star: parameter = outer radius, extra.x = glow reach
        float2 q = abs(p.local);
        q = q.x > q.y ? q : q.yx;
        float2 corner_ = float2(parameter, 0);
        float2 edge = parameter * 0.32 * 0.70710678 - corner_;
        float2 from = q - corner_;
        float side = sign(dot(from, float2(edge.y, -edge.x)));
        float distance = side * length(from - edge * saturate(dot(from, edge) / dot(edge, edge)));
        return shape(p, distance, p.extra.x);
    }
    if (kind == 4) {  // ring: parameter = radius, extra.x = half width, extra.y = glow reach
        return shape(p, abs(length(p.local) - parameter) - p.extra.x, p.extra.y);
    }
    if (kind == 5) {  // rectangle fading from colour to glow colour, top to bottom
        float4 mixed = lerp(p.color, p.glow, p.local.y / p.halfSize.y * 0.5 + 0.5);
        return dither(paint(mixed.rgb, mixed.a), p.position.xy);
    }
    if (kind == 6) {  // shock wave: parameter = radius, extra.x = band, extra.y = strength
        float at = (length(p.local) - parameter + p.extra.x) / p.extra.x;
        if (at < 0 || at > 1) return 0;
        float4 dim = float4(p.color.rgb, 0.45 * p.extra.y), bright = float4(lerp(p.color.rgb, 1, 0.7), 0.8 * p.extra.y);
        float4 c = at < 0.8 ? lerp(float4(dim.rgb, 0), dim, at / 0.8)
                 : at < 0.97 ? lerp(dim, bright, (at - 0.8) / 0.17) : lerp(bright, float4(dim.rgb, 0), (at - 0.97) / 0.03);
        return dither(paint(c.rgb, c.a), p.position.xy);
    }
    if (kind == 7) {  // rounded box: parameter = corner radius, extra.xy = half size, extra.z = glow reach
        return shape(p, roundedBox(p.local, p.extra.xy, parameter), p.extra.z);
    }
    if (kind == 8) return dither(edgeLight(p.position.xy), p.position.xy);
    if (kind == 9) return dither(aurora.Sample(smooth, p.uv), p.position.xy);
    if (kind == 10) {  // soft round light
        return dither(paint(p.color.rgb, p.color.a * saturate(1 - length(p.local / p.halfSize))), p.position.xy);
    }
    return 0;
}

float4 screenVertex(uint id : SV_VertexID) : SV_Position {
    return float4(float2((id << 1) & 2, id & 2) * float2(2, -2) + float2(-1, 1), 0, 1);
}

// Curtains of light, drawn small and stretched over the screen.
float4 auroraPixel(float4 at : SV_Position) : SV_Target {
    float2 p = at.xy / float2(240, 135);
    float4 sum = 0;
    for (int i = 0; i < 3; i++) {
        float u = p.x;
        float sway = sin(u * 5 + time * 0.22 + i * 2.1) + 0.6 * sin(u * 11 - time * 0.31 + i);
        float top = 0.1 + 0.09 * i + 0.08 * sway;
        float tall = 0.38 + 0.12 * sin(u * 7 + time * 0.4 + i * 3) + 0.12 * level;
        float folds = 0.55 + 0.45 * sin(u * 38 + time * 0.9 + 3 * sin(u * 6 + time * 0.2) + i);
        float down = (p.y - top) / tall;
        float light = smoothstep(-0.08, 0.3, down) * smoothstep(1.05, 0.2, down);
        sum += paint(lerp(body.rgb, tip.rgb, i / 2.0), auroraStrength * folds * light);
    }
    return saturate(sum);
}
