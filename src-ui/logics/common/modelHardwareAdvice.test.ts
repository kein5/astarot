import { test } from 'vitest';
import assert from 'node:assert/strict';
import { modelAdvice } from '../voice/modelHardwareAdvice.ts';
import type { AdvisedModel, HardwareDevice, HardwareState, ModelAdviceOptions } from '../voice/modelHardwareAdvice.ts';
import { unchecked } from '../test/hookHarness.ts';
const GiB=1024**3;
const models: AdvisedModel[]=[{id:'standard',guidance:{reference_memory_bytes:2*GiB,validation:{state:'passed'}}},
              {id:'small',guidance:{reference_memory_bytes:GiB,validation:{state:'passed'}}}];
const gpu=(free: number | null,total=8*GiB,kind: HardwareDevice['kind']='gpu'): HardwareDevice=>({name:'Vulkan0',kind,description:'GPU',memory_total:total,memory_free:free});
// Test data: a CPU row with only the fields the advice reads.
const cpu=(row: Partial<HardwareDevice>)=>unchecked<HardwareDevice>(row);
const snapshot=(devices: HardwareDevice[]): HardwareState=>({phase:'ready',devices,measured_at_ms:1000});
const advise=(hardware: HardwareState,extra: ModelAdviceOptions={})=>modelAdvice(models,hardware,{now:1000,reserveBytes:GiB,...extra});
test('select standard or small using current free memory plus margin, never total alone',()=>{
  assert.equal(advise(snapshot([gpu(4*GiB)])).recommended,'standard');
  assert.equal(advise(snapshot([gpu(2.5*GiB)])).recommended,'small');
  const low=advise(snapshot([gpu(.5*GiB)]));assert.equal(low.recommended,null);assert.equal(low.reason,'low_memory');
});
test('zero free is exhausted; missing/free stale/shared are unknown',()=>{
  assert.equal(advise(snapshot([gpu(0)])).reason,'low_memory');
  assert.equal(advise(snapshot([gpu(null)])).reason,'unknown_memory');
  // An integrated GPU is advised on only when an older version saved it by name.
  assert.equal(advise(snapshot([gpu(4*GiB,8*GiB,'igpu')]),{deviceMode:'Vulkan0'}).reason,'shared_memory');
  assert.equal(advise(snapshot([gpu(4*GiB)]),{now:121001}).reason,'stale');
});
test('does not add GPU memory or recommend the second GPU which runtime will not select',()=>{
  const result=advise(snapshot([gpu(.5*GiB),{...gpu(8*GiB),name:'Vulkan1'}]));
  assert.equal(result.device?.name,'Vulkan0');assert.equal(result.recommended,null);assert.equal(result.multiple,true);
  // A GPU whose memory the probe does not know counts as none: the engine runs on the one it does know.
  const unknown={...gpu(null,8*GiB),name:'Vulkan0',memory_total:null};
  assert.equal(advise(snapshot([unknown,{...gpu(4*GiB),name:'Vulkan1'}])).device?.name,'Vulkan1');
  assert.equal(advise(snapshot([{...gpu(4*GiB),name:'Vulkan1'},unknown])).device?.name,'Vulkan1');
});
test('a GPU named in the settings is the one advised on, not the first one listed',()=>{
  // The beta.5 PC: an integrated Vulkan0 listed first, the RTX chosen as Vulkan1.
  const devices=[gpu(16*GiB,16*GiB,'igpu'),{...gpu(4*GiB),name:'Vulkan1'}];
  const chosen=advise(snapshot(devices),{deviceMode:'Vulkan1'});
  assert.equal(chosen.device?.name,'Vulkan1');assert.equal(chosen.reason,'fits');assert.equal(chosen.recommended,'standard');
  // auto and gpu run on the separate GPU, never on the integrated one listed first.
  for(const deviceMode of ['auto','gpu']) assert.equal(advise(snapshot(devices),{deviceMode}).device?.name,'Vulkan1');
  assert.equal(advise(snapshot(devices),{deviceMode:'Vulkan9'}).device?.name,'Vulkan1');
  assert.equal(advise(snapshot([...devices,cpu({name:'CPU',kind:'cpu'})]),{deviceMode:'CPU'}).reason,'cpu');
});
test('CPU mode, unavailable probe and not yet tested variants cannot claim GPU suitability',()=>{
  assert.equal(advise(snapshot([gpu(8*GiB)]),{deviceMode:'cpu'}).reason,'cpu');
  assert.equal(advise(snapshot([cpu({kind:'cpu'})])).reason,'cpu');
  // With only an integrated GPU, auto runs on the CPU.
  assert.equal(advise(snapshot([gpu(4*GiB,8*GiB,'igpu'),cpu({name:'CPU',kind:'cpu'})])).reason,'cpu');
  assert.equal(advise({phase:'failed',devices:[]}).reason,'unknown');
  // Only an integrated GPU, and no CPU row in the probe: nothing is known of where it runs.
  assert.equal(advise(snapshot([gpu(4*GiB,8*GiB,'igpu')])).reason,'unknown');
  assert.equal(modelAdvice([{id:'pending',guidance:{reference_memory_bytes:GiB,validation:{state:'pending'}}}],snapshot([gpu(8*GiB)]),{now:1000,reserveBytes:GiB}).recommended,null);
});

// #1334: the core sends null for a model it has not measured (core_payloads.json); a passed model
// without a measured size, or with none, is not recommended on a guess.
test('a model without a measured memory size is never the recommended one',()=>{
  for (const reference_memory_bytes of [null, 0]) {
    const advice = modelAdvice([{id:'unmeasured',guidance:{reference_memory_bytes,validation:{state:'passed'}}}],snapshot([gpu(8*GiB)]),{now:1000,reserveBytes:GiB});
    assert.deepEqual([advice.recommended, advice.reason],[null,'unverified'],String(reference_memory_bytes));
  }
});
