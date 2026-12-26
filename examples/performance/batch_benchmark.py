"""Compare precompiled sequential and batch evaluation on a shared Context.

Run with a local release build: python examples/performance/batch_benchmark.py --threads 4
"""

import argparse
from collections.abc import Callable
from concurrent.futures import ThreadPoolExecutor
from statistics import median
from threading import Barrier
from time import perf_counter

import cel


def throughput(
    run: Callable[[], list[object]], size: int, rounds: int, repeats: int, workers: int
) -> float:
    ready = Barrier(workers)

    def worker() -> None:
        ready.wait()
        for _ in range(rounds):
            run()

    # Submit whole runs rather than paying for a thread handoff per evaluation.
    samples = []
    with ThreadPoolExecutor(max_workers=workers) as pool:
        for _ in range(repeats + 1):
            start = perf_counter()
            futures = [pool.submit(worker) for _ in range(workers)]
            for future in futures:
                future.result()
            samples.append(perf_counter() - start)
    return workers * rounds * size / median(samples[1:])  # discard warm-up


def benchmark(case: str, expressions: tuple[str, ...], size: int, args: argparse.Namespace) -> None:
    context = cel.Context({"x": 3, "data": {"ready": True}, "items": list(range(32))})
    programs = tuple(
        cel.compile(expressions[i % len(expressions)].format(i=i)) for i in range(size)
    )

    def sequential() -> list[object]:
        values = []
        for program in programs:
            try:
                values.append(program.execute(context))
            except KeyError as exc:
                values.append(("missing_key", exc.args[0]))
            except (ZeroDivisionError, RuntimeError) as exc:
                values.append(("evaluation_error", str(exc)))
        return values

    def batch() -> list[object]:
        return [
            r.value if r.error_kind is None else (r.error_kind, r.missing_key or r.message)
            for r in context.evaluate_many(programs)
        ]

    if sequential() != batch():
        raise ValueError(f"{case}: sequential and batch results differ")
    for workers in sorted({1, args.threads}):
        single_rate, batch_rate = (
            throughput(run, size, args.rounds, args.repeats, workers) for run in (sequential, batch)
        )
        print(
            f"{case:12} {size:4} {workers:7} {single_rate:15,.0f} {batch_rate:15,.0f} "
            f"{batch_rate / single_rate:7.2f}x"
        )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--size", type=int, nargs="+", default=[1, 4, 8, 16, 32, 64], help="batch size(s)"
    )
    parser.add_argument("--rounds", type=int, default=100, help="batches per worker per sample")
    parser.add_argument("--repeats", type=int, default=3, help="timed samples after warm-up")
    parser.add_argument("--threads", type=int, default=1, help="also measure this many workers")
    args = parser.parse_args()
    if min(*args.size, args.rounds, args.repeats, args.threads) < 1:
        parser.error("all counts must be positive")

    cases = {
        "arithmetic": ("x * 2 + {i}",),
        "predicate": ("data.ready && x > 0 && x + {i} < 1000 && size(items) > 0",),
        "missing": ("data['key{i}']",),
        "mixed": ("data.ready", "data['key{i}']", "x / 0", "x < {i}"),
        "macro": ("items.all(n, n + {i} >= 0)",),
    }
    print("case         size threads    sequential/s         batch/s  speedup")
    for case, expressions in cases.items():
        for size in args.size:
            benchmark(case, expressions, size, args)


if __name__ == "__main__":
    main()
