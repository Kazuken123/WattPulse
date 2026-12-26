import {
  mergeUiProps,
  Select,
  type SelectOption,
  type SelectProps,
} from '../ui';

export type { SelectOption };

export type SelectDropdownProps<T extends string | number> = SelectProps<T>;

/**
 * Standard field-styled dropdown preset inheriting from the shared `Select` bundle.
 * Accepts all `SelectProps` (`size`, `triggerVariant`, `optionLayout`, `vars`, `motionPreset`, icons, etc.).
 */
export function SelectDropdown<T extends string | number>(
  props: SelectDropdownProps<T>
) {
  const merged = mergeUiProps<SelectProps<T>>(
    {
      size: 'md',
      triggerVariant: 'field',
      optionLayout: 'compact',
      matchTriggerWidth: true,
      popoverMaxWidth: 268,
      maxHeight: 248,
    },
    props
  );

  return <Select<T> {...merged} />;
}
