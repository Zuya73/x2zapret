// 1024 groups across, 64 words per group. Buffer sizes are whole MiB.
RWBuffer<uint> outputValues : register(u0);
uint value(uint i) { return i * 0x9e3779b9u + 0x55aa55aau; }

[numthreads(64, 1, 1)]
void writeBase(uint3 pos : SV_DispatchThreadID)
{
    uint i = pos.y * 65536u + pos.x;
    outputValues[i] = value(i);
}

[numthreads(64, 1, 1)]
void writeInverse(uint3 pos : SV_DispatchThreadID)
{
    uint i = pos.y * 65536u + pos.x;
    outputValues[i] = ~value(i);
}
