# Trace a running workflow

## Inputs

- Working inputs are the relevant source and object links from `../AGENTS.md`.
- References are `../../../_templates/process.md` and `../CONTEXT.md`.

## Process

1. Copy the template for a flow that runs today. Set `consumes` and `produces` to relative links to the object cards.
2. Follow the input to the call that changes state and the consumer that observes it. Cite the lines that enforce the boundary. Describe what stays unchanged on refusal or failure.

## Outputs

One process card and its route from the [impact table](../effects/CONTEXT.md).

## Check

Walk a real invocation in source and a synthetic failure through the cited test or manual check. Follow [map maintenance](../CONTEXT.md#check).
