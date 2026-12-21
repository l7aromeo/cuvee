// A stand-in for D3DMetal with the one symbol cuvee-d3dmetal.dylib binds
// (D3DMetal.tbd), so the library loads outside Wine.
int D3D12CreateDevice(void) { return 0; }
