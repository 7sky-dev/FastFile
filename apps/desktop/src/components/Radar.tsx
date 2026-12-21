import { motion } from "motion/react";

/** Expanding rings around a pulsing dot: "searching the network". */
export function Radar({ size = 160 }: { size?: number }) {
  return (
    <div className="relative flex items-center justify-center" style={{ width: size, height: size }} aria-hidden>
      {[0, 1, 2].map((ring) => (
        <motion.span
          key={ring}
          className="border-accent/40 absolute rounded-full border"
          style={{ width: size, height: size }}
          initial={{ scale: 0.25, opacity: 0.9 }}
          animate={{ scale: 1, opacity: 0 }}
          transition={{ duration: 3, repeat: Infinity, delay: ring, ease: "easeOut" }}
        />
      ))}
      <span className="border-line absolute size-1/2 rounded-full border border-dashed" />
      <motion.span
        className="gradient-accent relative size-4 rounded-full shadow-[0_0_24px_var(--accent)]"
        animate={{ scale: [1, 1.18, 1] }}
        transition={{ duration: 1.6, repeat: Infinity }}
      />
    </div>
  );
}
