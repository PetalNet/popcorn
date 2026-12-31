# Design decentralized availability state, historical metrics, and forecasting model

Type: grilling
Status: open
Blocked by: 01, 06

## Question

Building on the serverless state architecture from [Evaluate serverless P2P state, membership, and availability history](./01-research-serverless-state-and-history.md) and identity/Collective rules from [Define Member identity, multi-Collective membership, invitations, and key lifecycle](./06-grilling-identity-collectives-and-trust.md):
1. What exact state is replicated per Collective (live Node status, Compute Targets, loaded vs installed models, queue depth, Quiet Hours window, historical uptime & contribute-vs-consume reciprocity metrics)?
2. How is historical state compacted/retained so storage stays bounded on home machines while still supporting availability forecasting and reciprocity visibility?
3. How does each Node locally compute future availability forecasts from historical Collective logs without a central server?
