import type { VariantProps } from "class-variance-authority"
import { cva } from "class-variance-authority"

export { default as Button } from "./Button.vue"

// Heights are 44px on touch widths and drop to the compact desktop size from lg up.
export const buttonVariants = cva(
  "inline-flex items-center justify-center gap-2 whitespace-nowrap rounded-md border border-transparent text-sm font-[550] transition-colors disabled:pointer-events-none disabled:opacity-50 [&_svg]:pointer-events-none [&_svg:not([class*='size-'])]:size-4.25 shrink-0 [&_svg]:shrink-0 aria-invalid:border-destructive",
  {
    variants: {
      variant: {
        default:
          "bg-primary text-primary-foreground hover:bg-primary-hover",
        destructive:
          "bg-destructive text-white hover:bg-destructive/90 dark:text-background",
        outline:
          "border-input bg-background hover:bg-accent hover:text-accent-foreground",
        "destructive-outline":
          "border-input bg-background text-destructive hover:bg-accent",
        secondary:
          "bg-secondary text-secondary-foreground hover:bg-secondary/80",
        ghost:
          "hover:bg-accent hover:text-accent-foreground",
        link: "text-foreground underline underline-offset-3 hover:text-primary",
      },
      size: {
        "default": "h-11 px-3.5 lg:h-9",
        "sm": "h-11 px-3 lg:h-8.5",
        "lg": "h-11 px-6 text-base",
        "icon": "size-11 lg:size-9",
        "icon-sm": "size-11 lg:size-8.5",
        "icon-lg": "size-11",
      },
    },
    defaultVariants: {
      variant: "default",
      size: "default",
    },
  },
)
export type ButtonVariants = VariantProps<typeof buttonVariants>
