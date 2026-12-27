// One thread per element. No floating-point tolerance and no out-of-range access.
RWBuffer<uint> outputValues : register(u0);
[numthreads(64, 1, 1)]
void main(uint3 pos : SV_DispatchThreadID)
{
    uint v = pos.x + 1u;
    [loop]
    for (uint k = 0u; k < 256u; k++) {
        v = v * 33u + pos.x + k + 1u;
        v ^= v >> 13;
    }
    outputValues[pos.x] = v;
}
