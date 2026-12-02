"""Compare section-vector storage precision with a bounded, read-only corpus sample."""

import argparse
from contextlib import closing
import json
from pathlib import Path
import random
import sqlite3

import numpy as np
from threadpoolctl import threadpool_limits


def compare(vectors, weights, seed_indices):
    counts = [len(v) for v in vectors]
    starts = np.cumsum([0, *counts])
    fp32 = np.concatenate(vectors)
    fp16 = fp32.astype(np.float16).astype(np.float32)
    overlaps, movements, top_one = [], [], []
    for seed in seed_indices:
        orders = []
        for matrix in (fp32, fp16):
            similarity = matrix[starts[seed]:starts[seed + 1]] @ matrix.T
            scores = []
            for index, weight in enumerate(weights):
                if index == seed:
                    continue
                pairing = similarity[:, starts[index]:starts[index + 1]]
                score = (pairing.max(axis=1) @ weights[seed] + pairing.max(axis=0) @ weight) / 2
                scores.append((-float(score), index))
            orders.append([index for _, index in sorted(scores)[:25]])
        full, compact = orders
        positions = {index: rank for rank, index in enumerate(compact)}
        shifts = [abs(rank - positions[index]) for rank, index in enumerate(full) if index in positions]
        overlaps.append(len(shifts) / len(full))
        movements.extend(shifts)
        top_one.append(full[0] == compact[0])
    return {
        "seedCount": len(seed_indices),
        "candidateCountPerSeed": len(vectors) - 1,
        "meanOverlapAt25": float(np.mean(overlaps)),
        "minimumOverlapAt25": min(overlaps),
        "top1Agreement": float(np.mean(top_one)),
        "meanPositionShiftAmongShared": float(np.mean(movements)) if movements else None,
        "maxPositionShiftAmongShared": max(movements, default=None),
        "fp32VectorBytes": fp32.nbytes,
        "fp16VectorBytes": fp32.size * np.dtype(np.float16).itemsize,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("index", type=Path)
    parser.add_argument("profile")
    parser.add_argument("--tracks", type=int, default=256, choices=range(26, 513), metavar="26..512")
    parser.add_argument("--seeds", type=int, default=64, choices=range(1, 129), metavar="1..128")
    args = parser.parse_args()
    rng = random.Random(2062)
    with closing(sqlite3.connect(args.index.resolve().as_uri() + "?mode=ro&immutable=1", uri=True)) as db:
        population = [
            row[0] for row in db.execute(
                "SELECT youtube_id FROM representations WHERE profile=? ORDER BY youtube_id", (args.profile,)
            )
        ]
        ids = sorted(rng.sample(population, min(len(population), args.tracks)))
        if len(ids) < 26:
            parser.error("The profile must contain at least 26 tracks")
        vectors, weights = [], []
        for track in ids:
            count, data, groups = db.execute(
                "SELECT group_count,vectors,groups FROM representations WHERE profile=? AND youtube_id=?",
                (args.profile, track),
            ).fetchone()
            vectors.append(np.frombuffer(data, dtype="<f4").reshape(count, 2304))
            durations = np.asarray([sum(end - start for start, end in spans)
                                    for _, _, spans in json.loads(groups)[:count]], dtype=np.float32)
            weights.append(durations / durations.sum())
    seeds = rng.sample(range(len(ids)), min(len(ids), args.seeds))
    with threadpool_limits(limits=2, user_api="blas"):
        result = compare(vectors, weights, seeds)
    print(json.dumps({"profile": args.profile, "corpusSize": len(population), **result}, indent=2))


if __name__ == "__main__":
    main()
