<script>
  let {name,size=20}= $props();
  const icons={
    type:'M4 5V3H20V5 M12 3V21M8 21H16',
    mic:'M9 5a3 3 0 0 1 6 0v7a3 3 0 0 1-6 0zM5 10v2a7 7 0 0 0 14 0v-2M12 19v3M9 22h6',
    send:'M21 3 3 10l8 3 3 8zM11 13 21 3',
    stop:'M5 5h14v14H5z',
    radio:'M12 9a3 3 0 1 0 .01 0M6.5 6.5a8 8 0 0 0 0 11M17.5 6.5a8 8 0 0 1 0 11M4 4a11.5 11.5 0 0 0 0 16M20 4a11.5 11.5 0 0 1 0 16',
    keyboard:'M4 5h16q2 0 2 2v10q0 2-2 2H4q-2 0-2-2V7q0-2 2-2zM6 9h.2M10 9h.2M14 9h.2M18 9h.2M6 12h.2M10 12h.2M14 12h.2M18 12h.2M8 15h8',
    audio:'M3 10v4M7.5 6v12M12 2v20M16.5 7v10M21 9v6',
    overlay:'M3 4H21V17H3zM8 21h8M12 17v4M6 8h8M6 11h5',
    reset:'M4 10a8 8 0 1 1 1 7M4 4v6h6',
    move:'M2 12h20M12 2v20M5 9l-3 3 3 3M19 9l3 3-3 3M9 5l3-3 3 3M9 19l3 3 3-3',
    open:'M10 5H4v15h15v-6M13 3h8v8M21 3 10 14',
    close:'M6 6l12 12M6 18 18 6',
    settings:'M3 6h4m4 0h10M3 12h10m4 0h4M3 18h4m4 0h10M7 4h4v4H7zM13 10h4v4h-4zM7 16h4v4H7z',
    arrow:'M4 12h16M15 7l5 5-5 5',
    play:'M6 4v16l13-8z',
    check:'M4 12l5 5L20 6',
    headset:'M3 15v-3a9 9 0 0 1 18 0v3M3 13h5v8H5l-2-2zM21 13h-5v8h3l2-2z'
  };
</script>
<svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
  <path d={icons[name]} />
</svg>
