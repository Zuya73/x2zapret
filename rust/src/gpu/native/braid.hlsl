// X2AIR / Flux braid. All coordinates and materials are procedural.
// Trace three interwoven tubes in object space. No external models or textures.
cbuffer Frame : register(b0) {
    float2 resolution;
    float seconds;
    float budget;
    float fps;
    float progress;
    float2 unusedData;
};

float4 vsMain(uint vertex : SV_VertexID) : SV_Position {
    float2 st = float2((vertex << 1) & 2, vertex & 2);
    return float4(st * float2(2,-2) + float2(-1,1), 0, 1);
}

float2 turn(float2 v, float a) {
    float c = cos(a), s = sin(a);
    return float2(v.x*c - v.y*s, v.x*s + v.y*c);
}
float3 localSpace(float3 v) {
    v.xy = turn(v.xy, 0.26 * seconds);
    v.yz = turn(v.yz, 0.56 + 0.43 * sin(0.53 * seconds));
    v.xz = turn(v.xz, 0.28 * cos(0.71 * seconds));
    return v;
}

// xyz = distance, index of the closest strand, signed cross-section angle input x.
// w = signed cross-section angle input y. Triple-angle identity avoids atan per step.
float4 braid(float3 p) {
    float r = length(p.xy);
    float2 unit = p.xy / max(r, 0.00001);
    float2 spin = unit * (float2(4, -4) * unit * unit + float2(-3, 3));
    float2 arm = turn(spin, 1.18 * seconds) * 0.195;
    float2 ortho = float2(-arm.y, arm.x) * 0.8660254;
    float2 band = float2(r - 0.78, p.z);
    float2 a = band - arm;
    float2 b = band + 0.5 * arm - ortho;
    float2 c = band + 0.5 * arm + ortho;
    float4 best = float4(dot(a,a), 0, a);
    if (dot(b,b) < best.x) best = float4(dot(b,b), 1, b);
    if (dot(c,c) < best.x) best = float4(dot(c,c), 2, c);
    best.x = sqrt(best.x) - 0.123;
    return best;
}
float3 surfNormal(float3 p) {
    float2 e = float2(1,-1) * 0.0009;
    return normalize(e.xyy * braid(p+e.xyy).x + e.yyx * braid(p+e.yyx).x
                   + e.yxy * braid(p+e.yxy).x + e.xxx * braid(p+e.xxx).x);
}
float noise2(float2 p) {
    float3 q = frac(p.xyx * float3(0.1031, 0.1030, 0.0973));
    q += dot(q, q.yzx + 33.33);
    return frac((q.x + q.y) * q.z);
}
float3 backdrop(float2 uv) {
    float r = length(uv);
    float3 bg = float3(0.0015, 0.003, 0.009);
    bg += lerp(float3(0.01,0.045,0.132), float3(0.065,0.008,0.092), saturate(uv.x*0.52+0.5))
        * exp(-3.1 * abs(r - 0.51));
    float2 cell = turn(uv, seconds * 0.019) * 38;
    float spark = noise2(floor(cell));
    float2 dp = frac(cell)-0.5;
    bg += float3(0.44,0.78,1.0)*smoothstep(0.89,1.0,spark)*exp(-180*dot(dp,dp));
    float2 oval = turn(uv, -0.31) * float2(0.64,1.28);
    float marks = pow(abs(cos(atan2(oval.y,oval.x)*90)), 24);
    bg += float3(0.045,0.115,0.16)*exp(-130*abs(length(oval)-0.93))*(0.25+marks);
    return bg;
}

float3 shade(float3 p, float3 viewDir, float4 hit) {
    float3 n = surfNormal(p);
    float3 key = localSpace(normalize(float3(-0.65,0.85,-0.65)));
    float3 rim = localSpace(normalize(float3(0.72,-0.28,0.5)));
    float diffuse = saturate(dot(n,key));
    float fresnel = pow(saturate(1.0-dot(n,viewDir)),3.0);
    float azimuth = atan2(p.y,p.x);
    float phase = atan2(hit.w,hit.z) - 3.0*azimuth - seconds*1.18;
    float twist = phase + 0.14*sin(7*azimuth+seconds*1.9) + 0.06*sin(13*azimuth+phase*2);
    float fibers = 0.5 + 0.5*cos(24*twist + 0.38*sin(31*azimuth+phase+seconds*3));
    float flow = 0.5 + 0.5*cos(4*azimuth + twist + seconds*2 + hit.y*2.094);
    float3 dye = (hit.y<0.5) ? float3(0.001,0.6,1.35) :
                 ((hit.y<1.5) ? float3(0.52,0.018,1.24) : float3(1.48,0.165,0.005));
    float light = 1;
    [loop]
    for (int j=1; j<=7; ++j) {
        float depth = 0.068*j;
        light = min(light,saturate(braid(p+key*depth+n*0.01).x*4.0/depth));
    }
    float shadow = saturate(0.15 + 0.85*braid(p+n*0.08).x/0.08);
    float3 col = dye*(0.032+1.15*light*diffuse+0.12*flow)*(0.26+0.74*fibers);
    col += pow(fibers,5) * (0.16+3.0*pow(flow,6)) * (0.18+dye);
    col += pow(saturate(dot(reflect(-key,n),viewDir)),48) * float3(1.7,1.9,2.1)*light;
    col += (dye + 0.15)*fresnel*1.35 + pow(saturate(dot(n,rim)),4)*float3(0.31,0.25,0.7);
    col *= shadow;
    return col;
}
// Each digit is five three-bit rows, least significant bit at the left.
uint glyph(uint code) {
    if (code == 0u) return 31599u; // 0
    if (code == 1u) return 29850u; // 1
    if (code == 2u) return 29671u; // 2
    if (code == 3u) return 31207u; // 3
    if (code == 4u) return 18925u; // 4
    if (code == 5u) return 31183u; // 5
    if (code == 6u) return 31695u; // 6
    if (code == 7u) return 18727u; // 7
    if (code == 8u) return 31727u; // 8
    if (code == 9u) return 31215u; // 9
    if (code == 10u) return 5071u; // F
    if (code == 11u) return 5103u; // P
    if (code == 12u) return 31183u; // S
    return 0u;
}

float3 meter(float2 pos, float3 col) {
    if (progress < 0.0) return col; // No synthetic benchmark numbers on static previews.
    float scale = resolution.y/180;
    if (pos.y > resolution.y - scale) {
        return (pos.x / resolution.x < progress) ? float3(0.35,0.93,0.96) : float3(0.10,0.15,0.22);
    }
    float2 q = floor(pos / scale) - float2(6,6);
    if (fps < 0.5 || q.x < -2 || q.y < -2 || q.x > 29 || q.y > 6) return col;
    float3 panel = float3(0.025,0.044,0.082);
    if (q.x < 0 || q.x > 27 || q.y < 0 || q.y > 4) return panel;
    uint slot = (uint)q.x / 4u;
    uint offset = (uint)q.x % 4u;
    if (offset >= 3u) return panel;
    uint code;
    if (slot < 4u) {
        uint divisor = slot==0u ? 1000u : (slot==1u ? 100u : (slot==2u ? 10u : 1u));
        uint value = (uint)min(9999.0, floor(fps + 0.5));
        if (value < divisor) return panel;
        code = (value/divisor)%10u;
    } else {
        code = 10u + slot - 4u;
    }
    uint bitIndex = (uint)q.y * 3u + offset;
    if (((glyph(code) >> bitIndex) & 1u) == 0u) return panel;
    return slot<4u ? float3(0.96,0.98,1.0) : float3(0.37,0.94,1.0);
}
float4 psMain(float4 screen : SV_Position) : SV_Target {
    float2 uv = (screen.xy*2 - resolution)/resolution.y;
    uv.y *= -1;
    float3 origin = localSpace(float3(0,0,-3.45));
    float3 ray = localSpace(normalize(float3(uv,2.52)));
    float3 color = backdrop(uv);
    float travel = 2.29;
    float glow = 0;
    [loop]
    for (int i=0; i<(int)budget; ++i) {
        float3 p = origin + travel*ray;
        float4 hit = braid(p);
        if (hit.x < 0.0012) {
            color = shade(p,-ray,hit);
            break;
        }
        glow += min(0.022,0.000055/(hit.x*hit.x+0.001));
        travel += 0.59 * hit.x;
        if (travel > 4.61) break;
    }
    color += float3(0.026,0.088,0.18) * glow;
    color = color / (1.0+color);
    return float4(meter(screen.xy,pow(saturate(color),0.50)),1);
}
