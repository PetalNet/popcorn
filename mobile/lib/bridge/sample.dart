import '../models/popcorn_models.dart';

CompanionState sampleState() {
  const coder = 'Qwen2.5 Coder 32B', mini = 'Llama 3.2 3B';
  const first = EndpointSummary(
    coder,
    'Q4_K_M · r3',
    'Family',
    'Studio',
    'RTX 4090',
    'a7',
    'Tools',
    false,
  );
  const models = [
    coder,
    mini,
    'Gemma 3 12B',
    'DeepSeek R1 14B',
    'Mistral 7B',
    'Qwen3 8B',
  ];
  final endpoints = [
    first,
    for (int i = 1; i <= 1500; i++)
      EndpointSummary(
        models[i % 6],
        'Q4_K_M · r1',
        'Workshop',
        'Desk $i',
        i.isEven ? 'RTX 4080' : 'M4 Max',
        'w$i',
        i % 3 == 0 ? 'Tools' : 'JSON schema',
        i % 5 == 0,
      ),
  ];
  const days = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'];
  const patterns = [
    '444010123214',
    '444002332104',
    '444011232304',
    '444101233214',
    '444000112104',
    '444032321004',
    '444112332104',
  ];
  return CompanionState(
    [
      OwnNode(
        'studio',
        'Studio',
        const ComputeTargetStatus(
          'RTX 4090',
          24,
          3,
          weights: 15,
          kv: 3,
          endpoint: first,
          requester: 'Sarah',
          harness: 'Claude Code',
          speed: 44,
          tokens: 312,
          elapsed: '7.1 s',
          wait: '0 / 1',
        ),
        38,
        80,
        [coder, mini],
        ['Qwen3 8B', 'Gemma 3 12B'],
        ['Mixtral 8×22B'],
      ),
      OwnNode(
        'mini',
        'M4 Mini',
        const ComputeTargetStatus('M4', 16, 4),
        12,
        48,
        [mini],
        ['Gemma 3 12B'],
        [coder],
        online: false,
      ),
      OwnNode(
        'air',
        'MacBook Air',
        const ComputeTargetStatus('M3', 16, 4),
        6,
        32,
        [mini],
        ['Qwen3 8B'],
        [coder],
      ),
    ],
    [
      const CollectiveSummary('Family', 5, 8, [
        'Sarah',
        'Alex',
        'Morgan',
        'Jamie',
      ]),
      const CollectiveSummary('Workshop', 682, 1500, ['Lee', 'Robin']),
    ],
    endpoints,
    [
      ModelRequestItem('r1', 'Gemma 3 12B', 'Family', 8, desired: 2),
      ModelRequestItem('r2', 'Qwen3 8B', 'Workshop', 5, claims: 2, desired: 2),
    ],
    UsageSummary(
      [
        for (int i = 0; i < 7; i++)
          (
            day: days[i],
            contributed: [4.1, 6.3, 5.2, 7.5, 2.1, 4.3, 5.7][i],
            consumed: [2.5, 4.1, 3.2, 2.6, 3.8, 1.2, 2.0][i],
            slots: patterns[i]
                .split('')
                .map((s) => HeatmapSlot.values[int.parse(s)])
                .toList(),
          ),
      ],
      1.4,
      .2,
      [
        (model: coder, when: '14:32', outcome: 'Completed', tokens: 1584),
        (model: mini, when: '11:08', outcome: 'Preempted (Wake)', tokens: 476),
      ],
    ),
  );
}
