import type { VcRuntimeCatalog } from "../../voice/useVcRuntimes.ts";
import { boolean, codec, listOf, number, object, string } from "./decode.ts";

export const vcRuntimeCatalog = codec<VcRuntimeCatalog>(object({
    roles: object({ onnx_cuda: string, onnx_directml: string, translation_llm: string }),
    runtimes: listOf(object({
        id: string, name: string, version: string, license: string, licenses: listOf(string), notice: string,
        download_bytes: number, disk_bytes: number, destination: string, gpu_ready: boolean, requires_gpu: boolean, device: string,
    })),
}));
